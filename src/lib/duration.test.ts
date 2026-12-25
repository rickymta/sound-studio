import { duration } from './duration';

test.each([
  [-1, '0:00'],
  [9.9, '0:09'],
  [65.4, '1:05'],
  [3605, '1:00:05'],
])('%s seconds reads %s', (seconds, text) => {
  expect(duration(seconds)).toBe(text);
});
