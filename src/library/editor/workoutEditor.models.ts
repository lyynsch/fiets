import {
  RepeatGroup,
  WorkoutBlock,
  WorkoutStep,
  WorkoutStepType,
  totalDuration,
} from '@/workout/workoutBlocks.models';
import { Cue, WorkoutCategory } from '@/workout/workoutLibrary.models';

/**
 * The workout as the editor changes it: each block with a `key` that stays while it moves, for
 * React. `toBlocks` drops the keys again.
 */
export type DraftStep = WorkoutStep & { key: string };
export type DraftGroup = Omit<RepeatGroup, 'blocks'> & { key: string; blocks: DraftStep[] };
export type DraftBlock = DraftStep | DraftGroup;

/** A cue in the draft: in the top-level block with `blockKey`, so it moves with it */
export type DraftCue = Omit<Cue, 'block'> & { blockKey: string };

export interface WorkoutDraft {
  name: string;
  category: WorkoutCategory | null;
  tags: string[];
  blocks: DraftBlock[];
  /** Kept as they came, with their blocks; `toCues` leaves out those of deleted blocks */
  cues: DraftCue[];
}

/** What the backend accepts (`fiets_workout::validation`), so a save that passes here goes through */
export const MAX_POWER = 10;
/** % of the trainer's range */
export const MAX_RESISTANCE = 100;
export const CADENCE_MIN = 20;
export const CADENCE_MAX = 200;
export const MAX_REPEAT = 255;
export const MAX_DURATION_MS = 24 * 60 * 60 * 1000;
/** As `MAX_TAGS` and `MAX_TAG_CHARS` in `fiets_store::workout_library` */
export const MAX_TAGS = 20;
export const MAX_TAG_LENGTH = 30;

const MINUTE = 60_000;
/** % where a resistance starts out in the editor; how hard that is depends on the trainer */
const DEFAULT_RESISTANCE = 40;

let nextKey = 0;
const newKey = () => `block-${nextKey++}`;

export const STEP_TYPES: { type: WorkoutStepType; label: string }[] = [
  { type: 'steadyState', label: 'Steady' },
  { type: 'ramp', label: 'Ramp' },
  { type: 'interval', label: 'Intervals' },
  { type: 'freeRide', label: 'Free ride' },
  { type: 'resistance', label: 'Resistance' },
];

/** A new block of the type, as a starting point */
export const newStep = (type: WorkoutStepType): DraftStep => {
  const key = newKey();
  switch (type) {
    case 'steadyState':
      return { key, type, duration: 5 * MINUTE, power: 0.6, cadence: null };
    case 'ramp':
      return { key, type, duration: 10 * MINUTE, powerLow: 0.4, powerHigh: 0.75, cadence: null };
    case 'interval':
      return {
        key,
        type,
        repeat: 5,
        onDuration: MINUTE,
        onPower: 1.1,
        onCadence: null,
        offDuration: MINUTE,
        offPower: 0.5,
        offCadence: null,
      };
    case 'freeRide':
      return { key, type, duration: 5 * MINUTE, cadence: null };
    case 'resistance':
      return { key, type, duration: MINUTE / 2, percent: DEFAULT_RESISTANCE, cadence: null };
  }
};

/** A new repeat group: 3 × (3 min at 90 %, 2 min at 55 %) */
export const newGroup = (): DraftGroup => ({
  key: newKey(),
  type: 'repeat',
  repeat: 3,
  blocks: [
    { key: newKey(), type: 'steadyState', duration: 3 * MINUTE, power: 0.9, cadence: null },
    { key: newKey(), type: 'steadyState', duration: 2 * MINUTE, power: 0.55, cadence: null },
  ],
});

/**
 * The block as another type, keeping what carries over: its key, duration, power and cadence.
 * Intervals become one block lasting as long as all their repeats, at their on power.
 */
export const changeType = (step: DraftStep, type: WorkoutStepType): DraftStep => {
  if (step.type === type) {
    return step;
  }
  const { key } = step;
  const base =
    step.type === 'interval'
      ? {
          duration: step.repeat * (step.onDuration + step.offDuration),
          power: step.onPower,
          cadence: step.onCadence,
        }
      : step.type === 'ramp'
        ? { duration: step.duration, power: step.powerHigh, cadence: step.cadence }
        : step.type === 'steadyState'
          ? { duration: step.duration, power: step.power, cadence: step.cadence }
          : { duration: step.duration, power: 0.6, cadence: step.cadence };
  switch (type) {
    case 'steadyState':
      return { key, type, duration: base.duration, power: base.power, cadence: base.cadence };
    case 'ramp':
      return {
        key,
        type,
        duration: base.duration,
        powerLow: Math.min(base.power, 0.5),
        powerHigh: base.power,
        cadence: base.cadence,
      };
    case 'interval':
      return {
        key,
        type,
        repeat: 5,
        onDuration: MINUTE,
        onPower: base.power,
        onCadence: base.cadence,
        offDuration: MINUTE,
        offPower: 0.5,
        offCadence: null,
      };
    case 'freeRide':
      return { key, type, duration: base.duration, cadence: base.cadence };
    case 'resistance':
      return {
        key,
        type,
        duration: base.duration,
        percent: DEFAULT_RESISTANCE,
        cadence: base.cadence,
      };
  }
};

/** The draft of a stored workout's blocks */
export const toDraftBlocks = (blocks: WorkoutBlock[]): DraftBlock[] =>
  blocks.map((block) =>
    block.type === 'repeat'
      ? {
          ...block,
          key: newKey(),
          blocks: block.blocks.map((step) => ({ ...step, key: newKey() })),
        }
      : { ...block, key: newKey() }
  );

/** The draft of a stored workout's cues, each in its block of `blocks` (`toDraftBlocks`) */
export const toDraftCues = (cues: Cue[], blocks: DraftBlock[]): DraftCue[] =>
  cues.flatMap(({ block, ...cue }) => {
    const blockKey = blocks[block]?.key;
    return blockKey === undefined ? [] : [{ ...cue, blockKey }];
  });

/**
 * The cues to save, each in its block's place now, in time order. A deleted block's cues go
 * with it; one its block no longer holds (it was made shorter), the backend drops.
 */
export const toCues = ({ blocks, cues }: Pick<WorkoutDraft, 'blocks' | 'cues'>): Cue[] => {
  const places = new Map(blocks.map((block, index) => [block.key, index]));
  return cues
    .flatMap(({ blockKey, offsetMs, message, durationMs }) => {
      const block = places.get(blockKey);
      return block === undefined ? [] : [{ block, offsetMs, message, durationMs }];
    })
    .sort((a, b) => a.block - b.block || a.offsetMs - b.offsetMs);
};

/** The draft's cues by their block's key, in time order */
export const cuesByBlock = (cues: DraftCue[]): Record<string, DraftCue[]> => {
  const byBlock: Record<string, DraftCue[]> = {};
  for (const cue of [...cues].sort((a, b) => a.offsetMs - b.offsetMs)) {
    (byBlock[cue.blockKey] ??= []).push(cue);
  }
  return byBlock;
};

/** The blocks to save, without the keys */
export const toBlocks = (blocks: DraftBlock[]): WorkoutBlock[] =>
  blocks.map((block) =>
    block.type === 'repeat'
      ? { type: 'repeat', repeat: block.repeat, blocks: toBlocks(block.blocks) as WorkoutStep[] }
      : withoutKey(block)
  );

const withoutKey = (step: DraftStep): WorkoutStep => {
  const copy: Partial<DraftStep> = { ...step };
  delete copy.key;
  return copy as WorkoutStep;
};

/** The list with the item at `index` moved by `delta` places; unchanged at either end */
export const move = <T>(items: T[], index: number, delta: number): T[] => {
  const target = index + delta;
  if (target < 0 || target >= items.length) {
    return items;
  }
  const moved = [...items];
  const [item] = moved.splice(index, 1);
  moved.splice(target, 0, item);
  return moved;
};

export const replaceAt = <T>(items: T[], index: number, item: T): T[] =>
  items.map((existing, i) => (i === index ? item : existing));

export const removeAt = <T>(items: T[], index: number): T[] => items.filter((_, i) => i !== index);

/** What is wrong with a draft: the name, the whole workout, and each block by key */
export interface DraftProblems {
  name?: string;
  workout?: string;
  blocks: Record<string, string>;
}

export const hasProblems = (problems: DraftProblems): boolean =>
  problems.name !== undefined ||
  problems.workout !== undefined ||
  Object.keys(problems.blocks).length > 0;

const isDuration = (ms: number) => Number.isFinite(ms) && ms > 0;
const isPower = (power: number) => Number.isFinite(power) && power >= 0 && power <= MAX_POWER;
const isCadence = (rpm: number | null) =>
  rpm === null || (Number.isInteger(rpm) && rpm >= CADENCE_MIN && rpm <= CADENCE_MAX);
const isRepeat = (repeat: number) =>
  Number.isInteger(repeat) && repeat >= 1 && repeat <= MAX_REPEAT;

const stepProblem = (step: DraftStep): string | undefined => {
  const durations =
    step.type === 'interval' ? [step.onDuration, step.offDuration] : [step.duration];
  const powers =
    step.type === 'interval'
      ? [step.onPower, step.offPower]
      : step.type === 'ramp'
        ? [step.powerLow, step.powerHigh]
        : step.type === 'steadyState'
          ? [step.power]
          : [];
  const cadences = step.type === 'interval' ? [step.onCadence, step.offCadence] : [step.cadence];
  if (step.type === 'interval' && !isRepeat(step.repeat)) {
    return `Repeat 1 to ${MAX_REPEAT} times.`;
  }
  if (!durations.every(isDuration)) {
    return 'Give it a duration.';
  }
  if (!powers.every(isPower)) {
    return `A power is from 0 to ${MAX_POWER * 100} % of FTP.`;
  }
  if (
    step.type === 'resistance' &&
    !(Number.isInteger(step.percent) && step.percent >= 0 && step.percent <= MAX_RESISTANCE)
  ) {
    return `A resistance is from 0 to ${MAX_RESISTANCE} %.`;
  }
  if (!cadences.every(isCadence)) {
    return `A cadence target is from ${CADENCE_MIN} to ${CADENCE_MAX} rpm.`;
  }
  return undefined;
};

/** The same rules as `validate_blocks` in the backend, plus a name */
export const draftProblems = (draft: WorkoutDraft): DraftProblems => {
  const problems: DraftProblems = { blocks: {} };
  if (draft.name.trim() === '') {
    problems.name = 'Give the workout a name.';
  }
  const check = (block: DraftBlock) => {
    if (block.type === 'repeat') {
      if (!isRepeat(block.repeat)) {
        problems.blocks[block.key] = `Repeat 1 to ${MAX_REPEAT} times.`;
      } else if (block.blocks.length === 0) {
        problems.blocks[block.key] = 'Add a block to repeat.';
      }
      block.blocks.forEach(check);
      return;
    }
    const problem = stepProblem(block);
    if (problem !== undefined) {
      problems.blocks[block.key] = problem;
    }
  };
  draft.blocks.forEach(check);
  if (draft.blocks.length === 0) {
    problems.workout = 'Add at least one block.';
  } else if (totalDuration(toBlocks(draft.blocks)) > MAX_DURATION_MS) {
    problems.workout = 'A workout lasts 24 hours at most.';
  }
  return problems;
};

/** Whether two drafts would save the same workout */
export const sameDraft = (a: WorkoutDraft, b: WorkoutDraft): boolean =>
  a.name.trim() === b.name.trim() &&
  a.category === b.category &&
  JSON.stringify(a.tags) === JSON.stringify(b.tags) &&
  JSON.stringify(toBlocks(a.blocks)) === JSON.stringify(toBlocks(b.blocks)) &&
  JSON.stringify(toCues(a)) === JSON.stringify(toCues(b));

/**
 * A duration as typed: "h:mm:ss", "m:ss", or whole minutes ("5"). Null when it can't be read.
 */
export const parseDuration = (text: string): number | null => {
  const trimmed = text.trim();
  if (/^\d+$/.test(trimmed)) {
    return Number(trimmed) * MINUTE;
  }
  const parts = trimmed.split(':');
  if (parts.length < 2 || parts.length > 3 || !parts.every((part) => /^\d+$/.test(part))) {
    return null;
  }
  const numbers = parts.map(Number);
  const [h, m, s] = numbers.length === 3 ? numbers : [0, ...numbers];
  if (s >= 60 || (numbers.length === 3 && m >= 60)) {
    return null;
  }
  return ((h * 60 + m) * 60 + s) * 1000;
};

/** A power (fraction of FTP) as the editor shows it: whole % of FTP */
export const displayPower = (power: number): number => Math.round(power * 100);

/** A power as typed in % of FTP, in whole steps, back to a fraction of FTP */
export const powerFromPercent = (percent: number): number => Math.round(percent) / 100;

/** Whether `tag` can join `tags`: as the backend keeps them, once each whatever their case */
export const canAddTag = (tags: string[], tag: string): boolean => {
  const trimmed = tag.trim().toLowerCase();
  return (
    trimmed !== '' &&
    [...tag.trim()].length <= MAX_TAG_LENGTH &&
    !tags.some((existing) => existing.toLowerCase() === trimmed)
  );
};
