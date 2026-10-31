import { Badge, Button, Icon, Text } from '@chakra-ui/react';
import { IconType } from 'react-icons';
import { LuBike, LuCircle, LuCircleCheck, LuCircleX } from 'react-icons/lu';
import { CalendarEntry, EntryStatus, entryName, entryStatus } from './calendar.models';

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

/** An entry in a calendar day: its status and name, which opens its details. */
export const EntryChip = ({ entry, onSelect }: { entry: CalendarEntry; onSelect: () => void }) => {
  const status = entryStatus(entry);
  const style = STATUS_STYLES[status];
  const name = entryName(entry);
  return (
    <Button
      size="2xs"
      variant="subtle"
      colorPalette={style.palette}
      width="full"
      justifyContent="flex-start"
      paddingX={1.5}
      aria-label={`${name}, ${style.label}`}
      title={name}
      onClick={onSelect}>
      <Icon as={style.icon} />
      <Text as="span" truncate>
        {name}
      </Text>
    </Button>
  );
};
