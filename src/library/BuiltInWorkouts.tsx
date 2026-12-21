import {
  Box,
  Card,
  Grid,
  Heading,
  HStack,
  Icon,
  SimpleGrid,
  Skeleton,
  Stack,
  Text,
} from '@chakra-ui/react';
import { useMemo } from 'react';
import { LuClock } from 'react-icons/lu';
import { errorMessage } from '@/errors';
import { asWorkoutBlock } from '@/workout/workoutBlocks.models';
import { WORKOUT_CATEGORIES } from '@/workout/workoutLibrary.models';
import { WorkoutProfile } from '@/workout/WorkoutProfile';
import { BuiltInWorkout, formatMinutes } from './builtIn.models';
import { useBuiltInWorkouts } from './useBuiltInWorkouts';

/** As in the rider's own list: as many columns as fit, none narrower than this */
const CARD_MIN_WIDTH = '15rem';
const CARD_COLUMNS = `repeat(auto-fill, minmax(${CARD_MIN_WIDTH}, 1fr))`;

/**
 * The workouts that come with Fiets, by zone, easiest first: each one's name, what it is for,
 * the lengths it can be made at and its profile at the first length offered. Open one to pick
 * a length, then ride, plan or save it.
 */
export const BuiltInWorkouts = ({ onOpen }: { onOpen: (builtInId: string) => void }) => {
  const workouts = useBuiltInWorkouts();

  if (workouts.isPending) {
    return (
      <SimpleGrid minChildWidth={CARD_MIN_WIDTH} gap={4} aria-busy="true">
        {Array.from({ length: 3 }, (_, i) => (
          <Skeleton key={i} height="40" borderRadius="l3" />
        ))}
      </SimpleGrid>
    );
  }
  if (workouts.isError) {
    return (
      <Text color="fg.error">
        The built-in workouts could not be loaded. {errorMessage(workouts.error)}
      </Text>
    );
  }

  return (
    <Stack gap={8}>
      <Text color="fg.muted" maxWidth="prose">
        Workouts for every zone, at the length you have: pick one, then its length, and it is made
        for that time. Saved to your library or planned, a workout keeps its length changeable until
        you edit its blocks.
      </Text>
      {WORKOUT_CATEGORIES.map(({ value, label }) => {
        const inZone = workouts.data.filter((workout) => workout.category === value);
        return (
          inZone.length > 0 && (
            <Stack as="section" key={value} gap={3}>
              <Heading as="h2" size="md">
                {label}
              </Heading>
              <Grid as="ul" templateColumns={CARD_COLUMNS} gap={4} listStyle="none">
                {inZone.map((workout) => (
                  <Box as="li" key={workout.builtInId}>
                    <BuiltInCard workout={workout} onOpen={() => onOpen(workout.builtInId)} />
                  </Box>
                ))}
              </Grid>
            </Stack>
          )
        );
      })}
    </Stack>
  );
};

const BuiltInCard = ({ workout, onOpen }: { workout: BuiltInWorkout; onOpen: () => void }) => {
  const blocks = useMemo(() => workout.blocks.map(asWorkoutBlock), [workout.blocks]);
  const first = workout.offeredMinutes[0] ?? workout.minutes;
  const last = workout.offeredMinutes[workout.offeredMinutes.length - 1] ?? workout.minutes;

  return (
    <Card.Root
      asChild
      size="sm"
      width="full"
      height="full"
      textAlign="start"
      cursor="pointer"
      transition="border-color 0.15s"
      _hover={{ borderColor: 'border.emphasized' }}
      focusRing="outside">
      <button type="button" onClick={onOpen}>
        <Card.Body gap={3} justifyContent="space-between">
          <Stack gap={1}>
            <Card.Title>{workout.name}</Card.Title>
            <HStack gap={1.5} color="fg.muted" textStyle="sm">
              <Icon as={LuClock} aria-hidden />
              <Text as="span">
                <Text as="span" srOnly>
                  Lengths{' '}
                </Text>
                {formatMinutes(first)} – {formatMinutes(last)}
              </Text>
            </HStack>
            <Text textStyle="sm" lineClamp={2} title={workout.description}>
              {workout.description}
            </Text>
          </Stack>
          <WorkoutProfile blocks={blocks} height="12" />
        </Card.Body>
      </button>
    </Card.Root>
  );
};
