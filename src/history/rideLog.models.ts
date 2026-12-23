import { formatDuration } from '@/calendar/calendar.models';
import { Intensity } from '@/workout/workoutProgress.models';
import { CompletedWorkoutDetail, StepAction, StepChange } from './history.models';

/** One line of what happened during a ride beside the plan */
export interface RideLogEntry {
  /** The time ridden when it happened, or began, as on the ride's chart */
  workoutMs: number;
  /** What it was about: "Interval 3 of 8", "Intensity", "Paused" */
  title: string;
  /** "+1:00, +10 W" */
  detail: string;
}

/** A value the rider tapped on from sooner than this was on the way to the next, not ridden */
const SETTLE_MS = 10_000;
/** A pause that begins sooner is the workout waiting for the first pedalling */
const START_MS = 5_000;
/** A hold let go sooner was a slip */
const MIN_HOLD_MS = 1_000;

/**
 * What happened during a ride beside the plan, in order: what the rider did to each interval as
 * one line, the intensity, and the pauses.
 */
export const rideLog = (ride: CompletedWorkoutDetail): RideLogEntry[] =>
  [...intervalEntries(ride), ...intensityEntries(ride), ...pauseEntries(ride)].sort(
    (a, b) => a.workoutMs - b.workoutMs
  );

const intervalEntries = ({
  stepChanges,
  stepCount,
  workoutMs: endMs,
}: CompletedWorkoutDetail): RideLogEntry[] => {
  // By where the interval starts in the ride, which a repeat of it doesn't share.
  const intervals = new Map<number, StepChange[]>();
  for (const change of stepChanges) {
    intervals.set(change.stepStartMs, [...(intervals.get(change.stepStartMs) ?? []), change]);
  }
  return [...intervals.values()].flatMap((changes) => {
    const parts = describeInterval(changes, endMs);
    return parts.length === 0
      ? []
      : [
          {
            workoutMs: changes[0].workoutMs,
            title: `Interval ${changes[0].step + 1} of ${stepCount}`,
            detail: parts.join(', '),
          },
        ];
  });
};

/** What the rider did to one interval, the same things taken together */
const describeInterval = (changes: StepChange[], endMs: number): string[] => {
  const of = <K extends StepAction['kind']>(kind: K) =>
    changes.flatMap(({ workoutMs, action }) =>
      action.kind === kind ? [{ workoutMs, ...(action as Extract<StepAction, { kind: K }>) }] : []
    );
  /** How long something lasted from `startMs`: until the first `kind` after it, or the ride's end */
  const lasted = (startMs: number, kind: StepAction['kind'], from: number) =>
    (changes.slice(from).find(({ action }) => action.kind === kind)?.workoutMs ?? endMs) - startMs;
  const sum = (values: number[]) => values.reduce((total, value) => total + value, 0);

  const extendedMs = sum(of('extended').map((action) => action.byMs));
  const heldMs = sum(
    changes.map(({ workoutMs, action }, i) =>
      action.kind === 'held' ? lasted(workoutMs, 'letGo', i) : 0
    )
  );
  const watts = settled(of('powerOffset').map((a) => ({ workoutMs: a.workoutMs, value: a.watts })));
  const resistance = settled(
    of('resistanceOffset').map((a) => ({ workoutMs: a.workoutMs, value: a.percent }))
  );
  const ergOff = changes.flatMap(({ workoutMs, action }, i) => {
    if (action.kind !== 'ergOff') {
      return [];
    }
    const on = changes.slice(i).some((later) => later.action.kind === 'ergOn');
    const time = on ? ` for ${formatDuration(lasted(workoutMs, 'ergOn', i))}` : '';
    return [`ERG off at ${action.resistance} %${time}`];
  });
  const repeats = of('repeated');
  const skipped = of('skipped');

  return [
    ...(extendedMs > 0 ? [`+${formatDuration(extendedMs)}`] : []),
    ...(heldMs >= MIN_HOLD_MS ? [`held ${formatDuration(heldMs)}`] : []),
    ...(watts.length > 0 ? [watts.map((value) => `${signed(value)} W`).join(' → ')] : []),
    ...ergOff,
    ...(resistance.length > 0
      ? [`resistance ${resistance.map((value) => `${signed(value)} %`).join(' → ')}`]
      : []),
    ...(repeats.length > 0
      ? [
          `repeated${repeats.length > 1 ? ` ${repeats.length}×` : ''} ` +
            `(+${formatDuration(sum(repeats.map((action) => action.byMs)))})`,
        ]
      : []),
    ...skipped.map((action) => `skipped the last ${formatDuration(action.leftMs)}`),
  ];
};

/** The offsets ridden, from 0, without those only tapped through; none when it stayed at 0 */
const settled = (offsets: { workoutMs: number; value: number }[]): number[] => {
  const ridden = offsets.filter(
    ({ workoutMs }, i) =>
      i === offsets.length - 1 || offsets[i + 1].workoutMs - workoutMs >= SETTLE_MS
  );
  return ridden
    .map(({ value }) => value)
    .filter((value, i, values) => value !== (i === 0 ? 0 : values[i - 1]));
};

const intensityEntries = ({ intensities }: CompletedWorkoutDetail): RideLogEntry[] => {
  // The first is what the ride started with.
  const ridden = intensities.filter(
    ({ workoutMs }, i) =>
      i === 0 ||
      i === intensities.length - 1 ||
      intensities[i + 1].workoutMs - workoutMs >= SETTLE_MS
  );
  return ridden.flatMap(({ workoutMs, intensity }, i) => {
    const detail = describeIntensity(intensity);
    return i === 0 || detail === describeIntensity(ridden[i - 1].intensity)
      ? []
      : [{ workoutMs, title: 'Intensity', detail }];
  });
};

const describeIntensity = ({ kind, value }: Intensity): string =>
  kind === 'percent' ? `${value} %` : `${signed(value)} W`;

const pauseEntries = ({ pauses }: CompletedWorkoutDetail): RideLogEntry[] =>
  pauses.flatMap(({ startMs, endMs, workoutMs }) =>
    endMs === null || workoutMs < START_MS
      ? []
      : [{ workoutMs, title: 'Paused', detail: formatDuration(endMs - startMs) }]
  );

const signed = (value: number): string => (value > 0 ? `+${value}` : `${value}`.replace('-', '−'));

/**
 * The row each of the chart's markers goes in, so close ones don't cover each other: the first
 * row with room, of at most `MARKER_ROWS`. `at` in order, `range` the chart's width in the same
 * unit.
 */
export const markerRows = (at: number[], range: number): number[] => {
  const last: number[] = Array.from({ length: MARKER_ROWS }, () => -Infinity);
  return at.map((x) => {
    const free = last.findIndex((previous) => x - previous >= MARKER_SPACE * range);
    // Without room in any: over the one furthest back.
    const row = free >= 0 ? free : last.indexOf(Math.min(...last));
    last[row] = x;
    return row;
  });
};

const MARKER_ROWS = 3;
/** A marker's width as a share of a narrow chart's (a phone's) */
const MARKER_SPACE = 0.06;
