import { HStack, Slider, Text } from '@chakra-ui/react';
import { useState } from 'react';
import { formatMinutes, nearestOffered } from './builtIn.models';

interface DurationSliderProps {
  /** The lengths to pick from, minutes, shortest first */
  offered: number[];
  /** The length now, minutes */
  value: number;
  /** A length picked: once the thumb is let go, or a key pressed */
  onCommit: (minutes: number) => void;
  disabled?: boolean;
}

/**
 * Picks a built-in workout's length from the ones it offers, by steps. The length shows while
 * dragging; it is committed when let go, so a saved workout isn't made again at every step.
 */
export const DurationSlider = ({ offered, value, onCommit, disabled }: DurationSliderProps) => {
  /** The step being dragged to, null while not dragging */
  const [dragged, setDragged] = useState<number | null>(null);
  const current = offered.indexOf(nearestOffered(offered, value));
  const shown = dragged ?? current;
  const minutesAt = (index: number) => offered[index] ?? value;
  const first = offered[0];
  const last = offered[offered.length - 1];

  return (
    <Slider.Root
      min={0}
      max={Math.max(offered.length - 1, 0)}
      step={1}
      value={[shown]}
      disabled={disabled || offered.length < 2}
      getAriaValueText={({ value: index }) => formatMinutes(minutesAt(index))}
      onValueChange={(e) => setDragged(e.value[0] ?? null)}
      onValueChangeEnd={(e) => {
        setDragged(null);
        const minutes = minutesAt(e.value[0] ?? current);
        if (minutes !== value) {
          onCommit(minutes);
        }
      }}>
      <HStack justifyContent="space-between" alignItems="baseline">
        <Slider.Label>Length</Slider.Label>
        <Text textStyle="2xl" fontWeight="semibold" fontVariantNumeric="tabular-nums">
          {formatMinutes(minutesAt(shown))}
        </Text>
      </HStack>
      <Slider.Control>
        <Slider.Track>
          <Slider.Range />
        </Slider.Track>
        <Slider.Thumbs />
      </Slider.Control>
      {first !== undefined && last !== undefined && (
        <HStack justifyContent="space-between" color="fg.muted" textStyle="xs">
          <Text>{formatMinutes(first)}</Text>
          <Text>{formatMinutes(last)}</Text>
        </HStack>
      )}
    </Slider.Root>
  );
};
