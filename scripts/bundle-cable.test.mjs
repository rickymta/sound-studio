// @vitest-environment node
import { expect, test } from 'vitest';
import { isPinned } from './bundle-cable.mjs';

test('a package other than the checked one is refused', () => {
  expect(isPinned(new Uint8Array())).toBe(false);
  expect(isPinned(new TextEncoder().encode('PK'))).toBe(false);
});
