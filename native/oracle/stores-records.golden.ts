import { test, vi } from 'vitest';
import {
  backupKey,
  createMemoryStorage,
  isRecord,
  loadVersioned,
  writeVersioned,
  type VersionedSchema,
} from '@/core/persistence/keyValue';
import { golden, Random } from './golden';

interface Data {
  name: string;
  size: number;
}

const schema: VersionedSchema<Data> = {
  key: 'test',
  version: 2,
  defaults: () => ({ name: 'default', size: 10 }),
  migrations: {
    2: (data) => (isRecord(data) ? { name: data.title, size: 12 } : data),
  },
  parse: (data) =>
    isRecord(data) && typeof data.name === 'string' && typeof data.size === 'number'
      ? { name: data.name, size: data.size }
      : null,
};

test('versioned records', () => {
  vi.spyOn(console, 'warn').mockImplementation(() => undefined);
  const random = new Random(11);
  const version = () =>
    random.pick([
      '0',
      '1',
      '2',
      '2',
      '3',
      '1.0',
      '1.5',
      '-1',
      '-0',
      '1e999',
      '1e300',
      '"2"',
      'null',
    ]);
  const text = () => random.pick(['"a"', '"Alex Doe"', '"\\u0001\\n\\/"', '""', '3', 'null']);
  const body = () =>
    random.pick([
      `{"name":${text()},"size":${random.pick(['1', '1.5', '-0', '100', '"x"'])}}`,
      `{"title":${text()}}`,
      `{"size":4,"name":${text()},"extra":[1,{"b":2,"a":1}]}`,
      '[1]',
      'null',
      '"s"',
    ]);
  const raw = (): string | null => {
    const roll = random.next();
    if (roll < 0.05) return null;
    if (roll < 0.1) return random.pick(['{nope', '', 'null', '[]', '5', '{"v":2}', '{"data":{}}']);
    return `{"v":${version()},"data":${body()}}`;
  };
  golden('core', 'stores_records', Array.from({ length: 400 }, raw), (stored) => {
    const storage = createMemoryStorage(stored === null ? {} : { test: stored });
    const data = loadVersioned(storage, schema);
    const backup = storage.getItem(backupKey('test'));
    writeVersioned(storage, schema, data);
    return { written: storage.getItem('test'), backedUp: backup !== null };
  });
});
