/** The squares of a QR code, as rows of ones and zeros. */
import { encode } from 'uqr';
import { test } from 'vitest';
import { golden, Random } from './golden';

test('qr', () => {
  const random = new Random(47);
  const letters = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_';
  const some = (length: number) =>
    Array.from({ length }, () => letters[random.int(0, letters.length - 1)]).join('');
  const texts = [
    ...['hello', 'HELLO 42', '5550123', 'sgnl://linkdevice?uuid=abc', 'Zoë', ''],
    ...Array.from({ length: 20 }, () => `https://signal.group/#${some(random.int(60, 90))}`),
  ];
  const bytes = Array.from({ length: 20 }, () =>
    Array.from({ length: random.int(1, 90) }, () => random.int(0, 255)),
  );
  golden('ui', 'qr', [...texts, ...bytes], (value) =>
    encode(value, { ecc: 'M', border: 0 }).data.map((row) =>
      row.map((dark) => (dark ? '1' : '0')).join(''),
    ),
  );
});
