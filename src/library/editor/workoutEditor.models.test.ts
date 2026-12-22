import { describe, expect, it } from 'vitest';
import {
  DraftBlock,
  DraftStep,
  MAX_TAG_LENGTH,
  WorkoutDraft,
  canAddTag,
  changeType,
  displayPower,
  draftProblems,
  hasProblems,
  move,
  newStep,
  powerFromPercent,
  removeAt,
  sameDraft,
  toCues,
  toDraftBlocks,
  toDraftCues,
} from './workoutEditor.models';
import { Cue } from '@/workout/workoutLibrary.models';

describe('powers in % of FTP', () => {
  it('shows a power as a whole percentage', () => {
    expect(displayPower(0.88)).toBe(88);
    expect(displayPower(0.07)).toBe(7);
    expect(displayPower(0.875)).toBe(88);
  });

  it('keeps what is typed in whole steps', () => {
    expect(powerFromPercent(88)).toBe(0.88);
    expect(powerFromPercent(87.5)).toBe(0.88);
  });
});

describe('canAddTag', () => {
  it('takes a new tag', () => {
    expect(canAddTag(['base'], 'indoor')).toBe(true);
  });

  it('refuses an empty tag', () => {
    expect(canAddTag([], '   ')).toBe(false);
  });

  it('refuses a tag it has, whatever its case or spaces', () => {
    expect(canAddTag(['Base'], ' base ')).toBe(false);
  });

  it('counts a tag up to the longest the backend keeps', () => {
    expect(canAddTag([], 'x'.repeat(MAX_TAG_LENGTH))).toBe(true);
    expect(canAddTag([], 'x'.repeat(MAX_TAG_LENGTH + 1))).toBe(false);
  });
});

describe('sameDraft', () => {
  const draft: WorkoutDraft = {
    name: 'A',
    category: 'tempo',
    tags: ['base'],
    blocks: [],
    cues: [],
  };

  it('is the same for the same workout', () => {
    expect(sameDraft(draft, { ...draft, name: ' A ' })).toBe(true);
  });

  it('notices another category or other tags', () => {
    expect(sameDraft(draft, { ...draft, category: null })).toBe(false);
    expect(sameDraft(draft, { ...draft, tags: [] })).toBe(false);
  });
});

describe('cues in the editor', () => {
  const cue = (block: number, offsetMs: number, message: string): Cue => ({
    block,
    offsetMs,
    message,
    durationMs: null,
  });
  const blocks = toDraftBlocks([
    { type: 'steadyState', duration: 60_000, power: 0.5, cadence: null },
    { type: 'steadyState', duration: 60_000, power: 0.9, cadence: null },
    { type: 'freeRide', duration: 60_000, cadence: null },
  ]);
  const stored = [
    cue(0, 0, 'Easy'),
    cue(1, 30_000, 'Halfway'),
    cue(1, 0, 'Harder'),
    cue(5, 0, 'Lost'),
  ];
  const cues = toDraftCues(stored, blocks);

  it('come back as they were, in time order, without any of a block there is not', () => {
    expect(toCues({ blocks, cues })).toEqual([
      cue(0, 0, 'Easy'),
      cue(1, 0, 'Harder'),
      cue(1, 30_000, 'Halfway'),
    ]);
  });

  it('move with their block', () => {
    expect(toCues({ blocks: move(blocks, 0, 2), cues })).toEqual([
      cue(0, 0, 'Harder'),
      cue(0, 30_000, 'Halfway'),
      cue(2, 0, 'Easy'),
    ]);
  });

  it('go with their block, and the draft is no longer the same', () => {
    const draft: WorkoutDraft = { name: 'A', category: null, tags: [], blocks, cues };
    const changed = { ...draft, blocks: removeAt(blocks, 1) };

    expect(toCues(changed)).toEqual([cue(0, 0, 'Easy')]);
    expect(sameDraft(draft, changed)).toBe(false);
    expect(sameDraft(draft, { ...draft, blocks: [...blocks, newStep('freeRide')] })).toBe(false);
  });
});

describe('a resistance block', () => {
  const problemsWith = (percent: number) => {
    const block = { ...newStep('resistance'), percent } as DraftBlock;
    return draftProblems({ name: 'A', category: null, tags: [], blocks: [block], cues: [] });
  };

  it('takes a whole percentage from 0 to 100', () => {
    expect(hasProblems(problemsWith(0))).toBe(false);
    expect(hasProblems(problemsWith(100))).toBe(false);
    expect(hasProblems(problemsWith(101))).toBe(true);
    expect(hasProblems(problemsWith(NaN))).toBe(true);
  });

  it('keeps the duration and cadence of the block it was made from', () => {
    const steady = { ...newStep('steadyState'), duration: 15_000, cadence: 110 } as DraftStep;

    expect(changeType(steady, 'resistance')).toMatchObject({
      key: steady.key,
      type: 'resistance',
      duration: 15_000,
      cadence: 110,
    });
  });
});
