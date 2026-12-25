import rust from '../../crates/karaoke-dsp/src/params.rs?raw';
import { barLevel, clampParam, dialText, PARAMS } from './params';

test('ranges and defaults are the ones in the Rust source', () => {
  const specs = [
    ...rust.matchAll(/spec\(ParamId::\w+, "(\w+)", ([-\d.]+), ([-\d.]+), ([-\d.]+)\)/g),
  ];
  expect(specs).toHaveLength(36);
  expect(Object.keys(PARAMS)).toEqual(specs.map((m) => m[1]));
  for (const [, key, min, max, initial] of specs) {
    expect(PARAMS[key as keyof typeof PARAMS], key).toMatchObject({
      min: Number(min),
      max: Number(max),
      initial: Number(initial),
    });
  }
});

test('values are limited to their range', () => {
  expect(clampParam('echoFeedback', 2)).toBe(0.85);
  expect(clampParam('musicPitch', -9)).toBe(-6);
});

test('values are shown without technical units', () => {
  expect(dialText('voiceGain', -60)).toBe('0');
  expect(dialText('voiceGain', 12)).toBe('100');
  expect(dialText('voiceLow', 3)).toBe('+3');
  expect(dialText('voiceLow', -2.5)).toBe('−2,5');
  expect(dialText('voiceLow', 0)).toBe('0');
  expect(dialText('musicBass', 2.5)).toBe('2,5');
  expect(dialText('echoMix', 0.35)).toBe('35%');
  expect(dialText('echoTimeMs', 320)).toBe('0,32 giây');
});

test('meter bars run from silence to full level', () => {
  expect(barLevel(0)).toBe(0);
  expect(barLevel(1)).toBe(1);
  expect(barLevel(0.001)).toBeCloseTo(0);
  expect(barLevel(0.1)).toBeCloseTo(2 / 3);
  expect(barLevel(3)).toBe(1);
});
