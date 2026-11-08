import {
  WORKOUT_CATEGORIES,
  WorkoutCategory,
  WorkoutSummary,
} from '@/workout/workoutLibrary.models';

const MINUTE = 60_000;

/** A duration range, each ending at the minute it names: 60:00 is in "30 to 60 min" */
const DURATION_RANGES = [
  { value: 'upTo30', label: 'Up to 30 min', aboveMs: -1, upToMs: 30 * MINUTE },
  { value: 'upTo60', label: '30 to 60 min', aboveMs: 30 * MINUTE, upToMs: 60 * MINUTE },
  { value: 'upTo90', label: '60 to 90 min', aboveMs: 60 * MINUTE, upToMs: 90 * MINUTE },
  { value: 'over90', label: 'Over 90 min', aboveMs: 90 * MINUTE, upToMs: Infinity },
] as const;

export type DurationFilter = 'any' | (typeof DURATION_RANGES)[number]['value'];

export const DURATION_FILTERS: { value: DurationFilter; label: string }[] = [
  { value: 'any', label: 'Any duration' },
  ...DURATION_RANGES,
];

/** A category, every category (`all`), or the workouts without one (`none`) */
export type CategoryFilter = WorkoutCategory | 'all' | 'none';

export const CATEGORY_FILTERS: { value: CategoryFilter; label: string }[] = [
  { value: 'all', label: 'All categories' },
  ...WORKOUT_CATEGORIES,
  { value: 'none', label: 'No category' },
];

export interface LibraryFilters {
  /** Part of the name, whatever its case */
  search: string;
  category: CategoryFilter;
  duration: DurationFilter;
  /** A workout must have all of these, whatever their case */
  tags: string[];
}

export const NO_FILTERS: LibraryFilters = {
  search: '',
  category: 'all',
  duration: 'any',
  tags: [],
};

export const isFiltering = (filters: LibraryFilters): boolean =>
  filters.search.trim() !== '' ||
  filters.category !== 'all' ||
  filters.duration !== 'any' ||
  filters.tags.length > 0;

const hasTag = (tags: string[], tag: string) =>
  tags.some((existing) => existing.toLowerCase() === tag.toLowerCase());

const inDuration = (durationMs: number, filter: DurationFilter) => {
  const range = DURATION_RANGES.find((r) => r.value === filter);
  return range === undefined || (durationMs > range.aboveMs && durationMs <= range.upToMs);
};

/** The workouts that pass every filter, in the order given */
export const filterWorkouts = (
  workouts: WorkoutSummary[],
  filters: LibraryFilters
): WorkoutSummary[] => {
  const search = filters.search.trim().toLowerCase();
  return workouts.filter(
    (workout) =>
      workout.name.toLowerCase().includes(search) &&
      (filters.category === 'all' || (workout.category ?? 'none') === filters.category) &&
      inDuration(workout.durationMs, filters.duration) &&
      filters.tags.every((tag) => hasTag(workout.tags, tag))
  );
};

/** Every tag in use, by name, once each whatever its case */
export const allTags = (workouts: WorkoutSummary[]): string[] => {
  const tags: string[] = [];
  for (const tag of workouts.flatMap((workout) => workout.tags)) {
    if (!hasTag(tags, tag)) {
      tags.push(tag);
    }
  }
  return tags.sort((a, b) => a.localeCompare(b, undefined, { sensitivity: 'base' }));
};

export const toggleTag = (tags: string[], tag: string): string[] =>
  hasTag(tags, tag)
    ? tags.filter((existing) => existing.toLowerCase() !== tag.toLowerCase())
    : [...tags, tag];

export interface CategoryGroup {
  label: string;
  workouts: WorkoutSummary[];
}

/** The workouts by category, easiest first, those without one last; no empty groups */
export const groupByCategory = (workouts: WorkoutSummary[]): CategoryGroup[] =>
  [
    ...WORKOUT_CATEGORIES.map(({ value, label }) => ({
      label,
      workouts: workouts.filter((workout) => workout.category === value),
    })),
    {
      label: 'No category',
      workouts: workouts.filter((workout) => workout.category === null),
    },
  ].filter((group) => group.workouts.length > 0);
