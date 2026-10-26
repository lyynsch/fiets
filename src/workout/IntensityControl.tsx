import { Button, Flex, SegmentGroup, Text } from '@chakra-ui/react';
import { invoke } from '@tauri-apps/api/core';
import { useCallback } from 'react';
import { showError } from '@/errors';
import { Intensity, IntensityKind, WorkoutProgress } from './workoutProgress.models';

/** How much one press makes the workout harder or easier. */
const STEP: Record<IntensityKind, number> = { offset: 5, percent: 1 };

/** The workout as planned. */
const NEUTRAL: Record<IntensityKind, Intensity> = {
  offset: { kind: 'offset', value: 0 },
  percent: { kind: 'percent', value: 100 },
};

const UNITS = [
  { value: 'percent', label: '%' },
  { value: 'offset', label: 'W' },
];

const UNIT_LABEL: Record<IntensityKind, string> = { offset: 'W', percent: '%' };

const isIntensityKind = (value: string | null): value is IntensityKind =>
  value === 'offset' || value === 'percent';

/** "+5 W on every target", "104 % of every target" */
const formatIntensity = ({ kind, value }: Intensity): string =>
  kind === 'offset'
    ? `${value > 0 ? '+' : ''}${value} W on every target`
    : `${value} % of every target`;

/**
 * The current intensity in the unit `kind`. An offset and a percentage agree on one power
 * only, so this keeps the target of a block at FTP (to the nearest percent).
 */
const inUnit = (kind: IntensityKind, { ftp, intensity }: WorkoutProgress): Intensity => {
  const atFtp =
    intensity.kind === 'offset' ? ftp + intensity.value : Math.round((ftp * intensity.value) / 100);
  return kind === 'offset'
    ? { kind, value: atFtp - ftp }
    : { kind, value: Math.round((atFtp * 100) / ftp) };
};

type IntensityControlProps = {
  progress: WorkoutProgress;
};

/**
 * Makes the running workout harder or easier, in watts added to each power target or a
 * percentage of it. Shows the backend's intensity, so it stays right after leaving the page.
 */
export const IntensityControl = ({ progress }: IntensityControlProps) => {
  const { intensity } = progress;
  const step = STEP[intensity.kind];
  const unit = UNIT_LABEL[intensity.kind];

  const setIntensity = useCallback((next: Intensity) => {
    invoke('set_workout_intensity', { intensity: next }).catch((e) => {
      showError('Failed to change the intensity', e);
    });
  }, []);

  return (
    <Flex direction="column" rowGap={2}>
      <Text>Intensity: {formatIntensity(intensity)}</Text>
      <Flex columnGap={2} alignItems="center">
        <SegmentGroup.Root
          value={intensity.kind}
          onValueChange={(e) => {
            if (isIntensityKind(e.value) && e.value !== intensity.kind) {
              setIntensity(inUnit(e.value, progress));
            }
          }}>
          <SegmentGroup.Indicator />
          <SegmentGroup.Items items={UNITS} />
        </SegmentGroup.Root>
        <Button onClick={() => setIntensity({ ...intensity, value: intensity.value - step })}>
          Easier (−{step} {unit})
        </Button>
        <Button onClick={() => setIntensity({ ...intensity, value: intensity.value + step })}>
          Harder (+{step} {unit})
        </Button>
        <Button
          variant="outline"
          onClick={() => setIntensity(NEUTRAL[intensity.kind])}
          disabled={intensity.value === NEUTRAL[intensity.kind].value}>
          Reset
        </Button>
      </Flex>
    </Flex>
  );
};
