import { Button, Card, EmptyState, Flex, Stack, Text } from '@chakra-ui/react';
import { useMemo } from 'react';
import { LuBike, LuLibrary, LuPlay } from 'react-icons/lu';
import { useNavigate } from 'react-router-dom';
import { showError } from '@/errors';
import { startOfDay } from '@/plan/plan.models';
import { usePlannedWorkouts, useSelectPlannedWorkout } from '@/plan/usePlannedWorkouts';

/**
 * Nothing selected yet: today's plans not ridden yet, each to ride, and the way to the library
 * to pick a workout there.
 */
export const PickWorkout = () => {
  const navigate = useNavigate();
  const [from, to] = useMemo(() => [startOfDay(new Date()), startOfDay(new Date(), 1)], []);
  const plans = usePlannedWorkouts(from, to);
  const selectPlan = useSelectPlannedWorkout();
  const today = (plans.data ?? []).filter(
    (plan) => plan.rides.length === 0 && plan.workoutId !== null
  );

  const ride = (id: number) =>
    selectPlan.mutate(id, {
      onError: (e) => showError('Failed to select the planned workout', e),
    });

  return (
    <Stack gap={6}>
      {today.length > 0 && (
        <Stack gap={3}>
          <Text fontWeight="semibold">Planned for today</Text>
          {today.map((plan) => (
            <Card.Root key={plan.id} size="sm">
              <Card.Body>
                <Flex justifyContent="space-between" alignItems="center" gap={4}>
                  <Stack gap={0}>
                    <Text fontWeight="semibold">{plan.workoutName}</Text>
                    {plan.note && (
                      <Text textStyle="sm" color="fg.muted">
                        {plan.note}
                      </Text>
                    )}
                  </Stack>
                  <Button
                    onClick={() => ride(plan.id)}
                    loading={selectPlan.isPending && selectPlan.variables === plan.id}>
                    <LuPlay /> Ride
                  </Button>
                </Flex>
              </Card.Body>
            </Card.Root>
          ))}
        </Stack>
      )}
      <EmptyState.Root borderWidth="1px" borderStyle="dashed" borderRadius="l3">
        <EmptyState.Content>
          <EmptyState.Indicator>
            <LuBike />
          </EmptyState.Indicator>
          <Stack textAlign="center" gap={1}>
            <EmptyState.Title>
              {today.length > 0 ? 'Or ride another workout' : 'Choose a workout to ride'}
            </EmptyState.Title>
            <EmptyState.Description>
              Pick one in the library and press Ride, or ride a plan from the calendar.
            </EmptyState.Description>
          </Stack>
          <Button variant="outline" onClick={() => navigate('/library')}>
            <LuLibrary /> Go to the library
          </Button>
        </EmptyState.Content>
      </EmptyState.Root>
    </Stack>
  );
};
