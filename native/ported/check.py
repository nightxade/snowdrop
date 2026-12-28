#!/usr/bin/env python3
"""Checks `journeys.txt` and `units.txt`: every journey and every file of unit tests of the web app has
a line, and every native test named there exists. Prints how many are still to be ported."""
import re
import sys
from pathlib import Path

NATIVE = Path(__file__).resolve().parent.parent


def journeys():
    names = set()
    for file in (NATIVE.parent / 'journeys').glob('test_*.py'):
        is_next = False
        for line in file.read_text().splitlines():
            is_next = is_next or line.startswith('@journey')
            function = re.match(r'def (\w+)\(', line)
            if function and is_next:
                names.add(function[1])
                is_next = False
    return names


def is_there(test):
    found = re.fullmatch(r'(\w[\w-]*)/(\w+(?:/\w+)?)::(\w+)', test)
    if not found:
        return False
    crate, file, name = found.groups()
    path = NATIVE / 'crates' / crate / 'tests' / f'{file}.rs'
    return path.is_file() and re.search(rf'#\[test\]\n(?:\s*#\[.*\n)*\s*fn {name}\(', path.read_text())


def units():
    root = NATIVE.parent
    return {str(file.relative_to(root)) for file in (root / 'src').rglob('*.test.ts*')}


def has_tests(place):
    crate, _, file = place.partition('/')
    path = NATIVE / 'crates' / crate / ('' if file.startswith('src/') else 'tests') / f'{file}.rs'
    return path.is_file() and '#[test]' in path.read_text()


def check(kind, known, separator, is_there):
    """Compares the list with what there is, prints how it stands, and returns what is wrong."""
    problems, listed, todo = [], {}, 0
    for line in (NATIVE / 'ported' / f'{kind}.txt').read_text().splitlines():
        if not line or line.startswith('#'):
            continue
        name, _, what = line.partition(' = ')
        if name in listed:
            problems.append(f'{name} is listed twice')
        listed[name] = what
        if what == 'todo':
            todo += 1
        elif not re.fullmatch(r'web only: \S.*', what):
            named = what.split(separator)
            problems += [f'{name}: no test {test}' for test in named if not is_there(test)]
    problems += [f'{name} has no line' for name in sorted(known - listed.keys())]
    problems += [f'{name} is not there any more' for name in sorted(listed.keys() - known)]
    print(f'{kind}: {len(listed) - todo} ported or web only, {todo} to do')
    return problems


def main():
    problems = check('journeys', journeys(), ', ', is_there)
    problems += check('units', units(), ' ', has_tests)
    for problem in problems:
        print(problem, file=sys.stderr)
    return bool(problems)


if __name__ == '__main__':
    sys.exit(main())
