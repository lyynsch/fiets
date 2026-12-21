import { describe, expect, it } from 'vitest';
import { WorkoutSummary } from '@/workout/workoutLibrary.models';
import {
  LibraryFilters,
  NO_FILTERS,
  allTags,
  filterWorkouts,
  groupByCategory,
  isFiltering,
  toggleTag,
} from './library.models';

const MINUTE = 60_000;

const workout = (id: number, overrides: Partial<WorkoutSummary>): WorkoutSummary => ({
  id,
  name: `Workout ${id}`,
  durationMs: 45 * MINUTE,
  importedAt: 0,
  category: null,
  tags: [],
  builtIn: null,
  ...overrides,
});

const ids = (workouts: WorkoutSummary[], filters: Partial<LibraryFilters>) =>
  filterWorkouts(workouts, { ...NO_FILTERS, ...filters }).map((w) => w.id);

describe('filterWorkouts', () => {
  it('keeps everything without filters', () => {
    expect(ids([workout(1, {}), workout(2, {})], {})).toEqual([1, 2]);
  });

  it('searches part of the name, whatever its case or the spaces around it', () => {
    const workouts = [workout(1, { name: 'Sweet Spot 3×8' }), workout(2, { name: 'Tempo' })];

    expect(ids(workouts, { search: '  sweet s ' })).toEqual([1]);
    expect(ids(workouts, { search: 'nothing' })).toEqual([]);
  });

  it('filters by a category, or by having none', () => {
    const workouts = [workout(1, { category: 'tempo' }), workout(2, { category: null })];

    expect(ids(workouts, { category: 'tempo' })).toEqual([1]);
    expect(ids(workouts, { category: 'none' })).toEqual([2]);
    expect(ids(workouts, { category: 'sprint' })).toEqual([]);
  });

  it('puts a duration on the edge in the range that ends there', () => {
    const workouts = [30, 31, 60, 61, 90, 91].map((minutes) =>
      workout(minutes, { durationMs: minutes * MINUTE })
    );

    expect(ids(workouts, { duration: 'upTo30' })).toEqual([30]);
    expect(ids(workouts, { duration: 'upTo60' })).toEqual([31, 60]);
    expect(ids(workouts, { duration: 'upTo90' })).toEqual([61, 90]);
    expect(ids(workouts, { duration: 'over90' })).toEqual([91]);
  });

  it('wants every selected tag, whatever its case', () => {
    const workouts = [workout(1, { tags: ['Base', 'indoor'] }), workout(2, { tags: ['base'] })];

    expect(ids(workouts, { tags: ['base'] })).toEqual([1, 2]);
    expect(ids(workouts, { tags: ['base', 'INDOOR'] })).toEqual([1]);
  });

  it('applies the filters together', () => {
    const workouts = [
      workout(1, { name: 'Sweet A', category: 'sweetSpot', tags: ['base'] }),
      workout(2, { name: 'Sweet B', category: 'tempo', tags: ['base'] }),
    ];

    expect(ids(workouts, { search: 'sweet', category: 'sweetSpot', tags: ['base'] })).toEqual([1]);
  });
});

describe('isFiltering', () => {
  it('is false without filters, and for spaces alone', () => {
    expect(isFiltering(NO_FILTERS)).toBe(false);
    expect(isFiltering({ ...NO_FILTERS, search: '  ' })).toBe(false);
  });

  it('is true with any filter', () => {
    expect(isFiltering({ ...NO_FILTERS, search: 'a' })).toBe(true);
    expect(isFiltering({ ...NO_FILTERS, category: 'none' })).toBe(true);
    expect(isFiltering({ ...NO_FILTERS, duration: 'over90' })).toBe(true);
    expect(isFiltering({ ...NO_FILTERS, tags: ['base'] })).toBe(true);
  });
});

describe('allTags', () => {
  it('has each tag once whatever its case, by name', () => {
    const workouts = [workout(1, { tags: ['indoor', 'Base'] }), workout(2, { tags: ['base'] })];

    expect(allTags(workouts)).toEqual(['Base', 'indoor']);
  });
});

describe('toggleTag', () => {
  it('adds a tag, and takes it away whatever its case', () => {
    expect(toggleTag(['a'], 'b')).toEqual(['a', 'b']);
    expect(toggleTag(['a', 'B'], 'b')).toEqual(['a']);
  });
});

describe('groupByCategory', () => {
  it('goes from the easiest category to the hardest, then those without one', () => {
    const groups = groupByCategory([
      workout(1, { category: null }),
      workout(2, { category: 'sprint' }),
      workout(3, { category: 'recovery' }),
    ]);

    expect(groups.map((g) => g.label)).toEqual(['Recovery', 'Sprint', 'No category']);
  });

  it('keeps the order within a group and leaves out empty groups', () => {
    const groups = groupByCategory([
      workout(1, { category: 'tempo' }),
      workout(2, { category: 'tempo' }),
    ]);

    expect(groups).toHaveLength(1);
    expect(groups[0].workouts.map((w) => w.id)).toEqual([1, 2]);
  });
});
