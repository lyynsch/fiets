import { Card, EmptyState, HStack, Icon, SimpleGrid, Skeleton, Text } from '@chakra-ui/react';
import { LuClock, LuLibrary } from 'react-icons/lu';
import { formatDuration } from '@/calendar/calendar.models';
import { errorMessage } from '@/errors';
import { Page } from '@/layout';
import { useWorkouts } from '@/workout/useWorkoutLibrary';
import { WorkoutSummary } from '@/workout/workoutLibrary.models';

/** As many columns as fit, none narrower than this */
const CARD_MIN_WIDTH = '14rem';

/** The workouts in the library, by name, as a grid of cards: each one's name and duration. */
export const LibraryPage = () => {
  const workouts = useWorkouts();

  return (
    <Page title="Library">
      {workouts.isPending ? (
        <SimpleGrid minChildWidth={CARD_MIN_WIDTH} gap={4} aria-busy="true">
          {Array.from({ length: 3 }, (_, i) => (
            <Skeleton key={i} height="24" borderRadius="l3" />
          ))}
        </SimpleGrid>
      ) : workouts.isError ? (
        <Text color="fg.error">
          The workouts could not be loaded. {errorMessage(workouts.error)}
        </Text>
      ) : workouts.data.length === 0 ? (
        <EmptyLibrary />
      ) : (
        <SimpleGrid as="ul" minChildWidth={CARD_MIN_WIDTH} gap={4} listStyle="none">
          {workouts.data.map((workout) => (
            <WorkoutCard key={workout.id} workout={workout} />
          ))}
        </SimpleGrid>
      )}
    </Page>
  );
};

const WorkoutCard = ({ workout }: { workout: WorkoutSummary }) => (
  <Card.Root as="li" size="sm">
    <Card.Body gap={2}>
      <Card.Title lineClamp={2} title={workout.name}>
        {workout.name}
      </Card.Title>
      <HStack gap={1.5} color="fg.muted" textStyle="sm">
        <Icon as={LuClock} aria-hidden />
        <Text as="span">
          <Text as="span" srOnly>
            Duration{' '}
          </Text>
          {formatDuration(workout.durationMs)}
        </Text>
      </HStack>
    </Card.Body>
  </Card.Root>
);

const EmptyLibrary = () => (
  <EmptyState.Root>
    <EmptyState.Content>
      <EmptyState.Indicator>
        <LuLibrary />
      </EmptyState.Indicator>
      <EmptyState.Title>No workouts yet</EmptyState.Title>
      <EmptyState.Description>
        Import a workout file on the Workout page and it shows up here.
      </EmptyState.Description>
    </EmptyState.Content>
  </EmptyState.Root>
);
