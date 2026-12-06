import { Badge, Button, ButtonProps, HStack, Icon, Text } from '@chakra-ui/react';
import { forwardRef } from 'react';
import { IconType } from 'react-icons';
import { LuBike, LuCircle, LuCircleCheck, LuCircleX } from 'react-icons/lu';
import { StoredWorkoutProfile } from '@/workout/WorkoutProfile';
import {
  CalendarEntry,
  EntryStatus,
  entryName,
  entryStatus,
  entryWorkoutId,
} from './calendar.models';

interface StatusStyle {
  label: string;
  palette: string;
  icon: IconType;
}

export const STATUS_STYLES: Record<EntryStatus, StatusStyle> = {
  planned: { label: 'Planned', palette: 'blue', icon: LuCircle },
  done: { label: 'Done', palette: 'green', icon: LuCircleCheck },
  missed: { label: 'Missed', palette: 'red', icon: LuCircleX },
  ridden: { label: 'Ridden', palette: 'teal', icon: LuBike },
};

export const StatusIcon = ({ status }: { status: EntryStatus }) => {
  const style = STATUS_STYLES[status];
  return <Icon as={style.icon} colorPalette={style.palette} color="colorPalette.fg" />;
};

export const StatusBadge = ({ status }: { status: EntryStatus }) => {
  const style = STATUS_STYLES[status];
  return (
    <Badge colorPalette={style.palette} variant="subtle">
      {style.label}
    </Badge>
  );
};

interface EntryChipProps extends Omit<ButtonProps, 'onSelect'> {
  entry: CalendarEntry;
  onSelect: () => void;
}

/**
 * An entry in a calendar day: its status, name and the workout's power profile, which opens its
 * details. The other props (a drag's) go to the button.
 */
export const EntryChip = forwardRef<HTMLButtonElement, EntryChipProps>(
  ({ entry, onSelect, ...buttonProps }, ref) => {
    const status = entryStatus(entry);
    const style = STATUS_STYLES[status];
    const name = entryName(entry);
    const workoutId = entryWorkoutId(entry);
    return (
      <Button
        ref={ref}
        size="2xs"
        variant="subtle"
        colorPalette={style.palette}
        width="full"
        height="auto"
        flexDirection="column"
        alignItems="stretch"
        gap={1}
        paddingX={1.5}
        paddingY={1}
        aria-label={`${name}, ${style.label}`}
        title={name}
        onClick={onSelect}
        {...buttonProps}>
        <HStack gap={1.5} minWidth={0}>
          <Icon as={style.icon} flexShrink={0} />
          <Text as="span" truncate>
            {name}
          </Text>
        </HStack>
        {workoutId !== null && (
          <StoredWorkoutProfile
            workoutId={workoutId}
            height="5"
            borderRadius="xs"
            overflow="hidden"
            aria-hidden
          />
        )}
      </Button>
    );
  }
);
EntryChip.displayName = 'EntryChip';
