import { Button, Group, Stack, Text } from '@chakra-ui/react';
import { showError } from '@/errors';
import { CompletedWorkoutSummary, PERCEIVED_EFFORTS, PerceivedEffort } from './history.models';
import { useSetPerceivedEffort } from './useHistory';

/**
 * Asks the rider how hard a ride felt: easy, moderate, hard or very hard. A pick is saved at
 * once; picking it again clears it. The summary after a ride and the calendar's ride details
 * show it alike.
 */
export const PerceivedEffortPicker = ({ ride }: { ride: CompletedWorkoutSummary }) => {
  const setEffort = useSetPerceivedEffort();
  // The pick shows at once, before the ride is reloaded with it
  const effort = setEffort.isPending ? setEffort.variables.effort : ride.perceivedEffort;

  const pick = (picked: PerceivedEffort) =>
    setEffort.mutate(
      { id: ride.id, effort: picked === effort ? null : picked },
      { onError: (e) => showError('Could not save how hard the ride felt', e) }
    );

  return (
    <Stack gap={2}>
      <Text id={`perceived-effort-${ride.id}`} fontWeight="medium">
        How hard did it feel?
      </Text>
      <Group
        role="group"
        aria-labelledby={`perceived-effort-${ride.id}`}
        attached
        flexWrap="wrap"
        maxW="full">
        {PERCEIVED_EFFORTS.map(({ value, label, color }) => {
          const selected = value === effort;
          return (
            <Button
              key={value}
              size="sm"
              colorPalette={selected ? color : 'gray'}
              variant={selected ? 'solid' : 'outline'}
              aria-pressed={selected}
              onClick={() => pick(value)}>
              {label}
            </Button>
          );
        })}
      </Group>
    </Stack>
  );
};
