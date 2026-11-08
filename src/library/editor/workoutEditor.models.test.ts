import { describe, expect, it } from 'vitest';
import {
  MAX_TAG_LENGTH,
  WorkoutDraft,
  canAddTag,
  displayPower,
  powerFromPercent,
  sameDraft,
} from './workoutEditor.models';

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
  const draft: WorkoutDraft = { name: 'A', category: 'tempo', tags: ['base'], blocks: [] };

  it('is the same for the same workout', () => {
    expect(sameDraft(draft, { ...draft, name: ' A ' })).toBe(true);
  });

  it('notices another category or other tags', () => {
    expect(sameDraft(draft, { ...draft, category: null })).toBe(false);
    expect(sameDraft(draft, { ...draft, tags: [] })).toBe(false);
  });
});
