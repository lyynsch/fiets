import { Badge, Flex, Heading, IconButton, Text } from '@chakra-ui/react';
import { useState } from 'react';
import { LuTrash2 } from 'react-icons/lu';
import { errorMessage, showError } from '@/errors';
import { RecordingChart } from '@/workout/RecordingChart';
import { CompletedWorkoutSummary, WorkoutEnd } from './history.models';
import { useCompletedWorkout, useCompletedWorkouts, useDeleteCompletedWorkout } from './useHistory';

const END_LABELS: Record<WorkoutEnd, string> = {
  finished: 'Finished',
  stopped: 'Stopped',
  recovered: 'Recovered',
};

const DELETED_WORKOUT = 'Deleted workout';

/** h:mm:ss, or m:ss under an hour */
const formatDuration = (ms: number): string => {
  const seconds = Math.floor(ms / 1000);
  const [h, m, s] = [Math.floor(seconds / 3600), Math.floor(seconds / 60) % 60, seconds % 60];
  const mmss = `${String(m).padStart(h > 0 ? 2 : 1, '0')}:${String(s).padStart(2, '0')}`;
  return h > 0 ? `${h}:${mmss}` : mmss;
};

/**
 * The completed workouts, the latest first. Clicking one shows its chart below the list.
 */
export const HistoryPage = () => {
  const { data: workouts, error } = useCompletedWorkouts();
  const [selectedId, setSelectedId] = useState<number | null>(null);

  return (
    <Flex direction="column" rowGap={6}>
      <Heading>History</Heading>
      {error && <Text color="fg.error">{errorMessage(error)}</Text>}
      {workouts?.length === 0 && <Text>No completed workouts yet.</Text>}
      <Flex direction="column" rowGap={1}>
        {workouts?.map((workout) => (
          <HistoryItem
            key={workout.id}
            workout={workout}
            isSelected={workout.id === selectedId}
            onSelect={() => setSelectedId(workout.id)}
            onDeleted={() => setSelectedId((id) => (id === workout.id ? null : id))}
          />
        ))}
      </Flex>
      {selectedId !== null && <CompletedWorkoutChart id={selectedId} />}
    </Flex>
  );
};

interface HistoryItemProps {
  workout: CompletedWorkoutSummary;
  isSelected: boolean;
  onSelect: () => void;
  onDeleted: () => void;
}

const HistoryItem = ({ workout, isSelected, onSelect, onDeleted }: HistoryItemProps) => {
  const remove = useDeleteCompletedWorkout();

  const deleteWorkout = () => {
    remove.mutate(workout.id, {
      onSuccess: onDeleted,
      onError: (e) => showError('Failed to delete the workout', e),
    });
  };

  return (
    <Flex
      columnGap={4}
      alignItems="center"
      paddingX={2}
      borderRadius="md"
      cursor="pointer"
      bg={isSelected ? 'bg.emphasized' : undefined}
      onClick={onSelect}>
      <Text minWidth="10rem">{new Date(workout.startedAt).toLocaleString()}</Text>
      <Text flex={1}>{workout.workoutName ?? DELETED_WORKOUT}</Text>
      <Text>{formatDuration(workout.workoutMs)}</Text>
      <Badge>{END_LABELS[workout.end]}</Badge>
      <IconButton
        aria-label="Delete"
        size="sm"
        variant="ghost"
        disabled={remove.isPending}
        onClick={(e) => {
          e.stopPropagation();
          deleteWorkout();
        }}>
        <LuTrash2 />
      </IconButton>
    </Flex>
  );
};

const CompletedWorkoutChart = ({ id }: { id: number }) => {
  const { data: workout, error } = useCompletedWorkout(id);

  if (error) {
    return <Text color="fg.error">{errorMessage(error)}</Text>;
  }
  if (!workout) {
    return null;
  }
  return (
    <Flex direction="column" rowGap={2}>
      <Heading size="md">{workout.workoutName ?? DELETED_WORKOUT}</Heading>
      <Text>
        {formatDuration(workout.workoutMs)} ridden, {formatDuration(workout.pausedMs)} paused, FTP{' '}
        {workout.ftp} W
      </Text>
      <RecordingChart series={workout.series} />
    </Flex>
  );
};
