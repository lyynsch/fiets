import { Box, BoxProps, Skeleton } from '@chakra-ui/react';
import { useMemo } from 'react';
import { useWorkout } from './useWorkoutLibrary';
import { WorkoutBlock, asWorkoutBlock } from './workoutBlocks.models';
import { profileShapes, zoneColor, tokenVar } from './workoutProfile.models';

interface WorkoutProfileProps extends Omit<BoxProps, 'children'> {
  blocks: WorkoutBlock[];
}

/** Never lower than this at the top, as a fraction of FTP, so easy workouts look easy */
const MIN_TOP = 1.2;

/**
 * The workout's target power over time, each stretch colored by its zone. It stretches to the
 * box's width and height.
 */
export const WorkoutProfile = ({ blocks, ...boxProps }: WorkoutProfileProps) => {
  const shapes = useMemo(() => profileShapes(blocks), [blocks]);
  const totalMs = shapes.reduce((sum, shape) => sum + shape.durationMs, 0);
  const top = Math.max(MIN_TOP, ...shapes.flatMap((shape) => [shape.from, shape.to]));

  return (
    <Box role="img" aria-label="Power profile" {...boxProps}>
      {totalMs > 0 && Number.isFinite(totalMs) && (
        <svg
          width="100%"
          height="100%"
          viewBox={`0 0 ${totalMs} ${top}`}
          preserveAspectRatio="none"
          // Inline, as a button sizes the icons in it to 1em.
          style={{ display: 'block', width: '100%', height: '100%' }}>
          {shapes.map((shape, i) => {
            const [x0, x1] = [shape.startMs, shape.startMs + shape.durationMs];
            const color = shape.free
              ? 'var(--chakra-colors-gray-muted)'
              : tokenVar(zoneColor((shape.from + shape.to) / 2));
            return (
              <polygon
                key={i}
                points={`${x0},${top} ${x0},${top - shape.from} ${x1},${top - shape.to} ${x1},${top}`}
                fill={color}
                stroke="var(--chakra-colors-bg-panel)"
                strokeWidth={0.5}
                vectorEffect="non-scaling-stroke"
              />
            );
          })}
        </svg>
      )}
    </Box>
  );
};

/**
 * A stored workout's power profile, loaded on its own (`get_workout`): the library's list and the
 * calendar's entries have no blocks. A plan's own workout from intervals.icu loads the same way.
 */
export const StoredWorkoutProfile = ({
  workoutId,
  ...boxProps
}: { workoutId: number } & Omit<WorkoutProfileProps, 'blocks'>) => {
  const workout = useWorkout(workoutId);
  const blocks = useMemo(() => workout.data?.blocks.map(asWorkoutBlock), [workout.data]);
  if (workout.isPending) {
    return <Skeleton {...boxProps} />;
  }
  // A workout that can't be read still has its name and duration; it just has no profile.
  return blocks ? <WorkoutProfile blocks={blocks} {...boxProps} /> : <Box {...boxProps} />;
};
