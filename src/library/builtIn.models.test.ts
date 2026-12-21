import { describe, expect, it } from 'vitest';
import {
  MainSet,
  describeMainSet,
  describeRests,
  formatMinutes,
  formatSpan,
  nearestOffered,
} from './builtIn.models';

const vo2: MainSet = {
  sets: 1,
  reps: 5,
  effortMs: 240_000,
  power: 1.15,
  underPower: null,
  restMs: 240_000,
  setRestMs: 0,
};

describe('formatMinutes', () => {
  it('writes minutes below an hour and hours with their minutes above', () => {
    expect(formatMinutes(45)).toBe('45 min');
    expect(formatMinutes(60)).toBe('1 h');
    expect(formatMinutes(90)).toBe('1 h 30');
    expect(formatMinutes(125)).toBe('2 h 05');
  });
});

describe('formatSpan', () => {
  it('writes seconds, whole minutes and minutes with seconds', () => {
    expect(formatSpan(30_000)).toBe('30 s');
    expect(formatSpan(240_000)).toBe('4 min');
    expect(formatSpan(90_000)).toBe('1:30 min');
  });
});

describe('describeMainSet', () => {
  it('says how many efforts of what length at what power', () => {
    expect(describeMainSet(vo2)).toBe('5 × 4 min at 115 %');
  });

  it('counts the sets first when there are several', () => {
    expect(describeMainSet({ ...vo2, sets: 2, reps: 12, effortMs: 30_000, power: 1.2 })).toBe(
      '2 × 12 × 30 s at 120 %'
    );
  });

  it('gives an over-under both powers', () => {
    expect(
      describeMainSet({ ...vo2, reps: 3, effortMs: 720_000, power: 1.05, underPower: 0.95 })
    ).toBe('3 × 12 min over-unders 95/105 %');
  });

  it('calls a ride without a main set steady', () => {
    expect(describeMainSet(null)).toBe('Steady');
  });
});

describe('describeRests', () => {
  it('has the rest after each effort, and between sets when there are several', () => {
    expect(describeRests(vo2)).toBe('4 min easy after each');
    expect(describeRests({ ...vo2, sets: 2, restMs: 30_000, setRestMs: 300_000 })).toBe(
      '30 s easy after each, 5 min between sets'
    );
  });
});

describe('nearestOffered', () => {
  it('finds the offered length nearest the one asked', () => {
    expect(nearestOffered([40, 45, 60, 75], 60)).toBe(60);
    expect(nearestOffered([40, 45, 60, 75], 70)).toBe(75);
    expect(nearestOffered([40, 45, 60, 75], 10)).toBe(40);
  });
});
