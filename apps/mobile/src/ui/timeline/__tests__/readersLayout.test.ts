import { keepsReadersColumn } from '../readersLayout';

it('should keep the readers column on a tablet', () => {
  expect(keepsReadersColumn(768)).toBe(true);
});

it('should put the readers under the message on a large phone', () => {
  expect(keepsReadersColumn(440)).toBe(false);
});
