import {
  Box,
  Button,
  Circle,
  Flex,
  Grid,
  Heading,
  IconButton,
  Stack,
  Text,
} from '@chakra-ui/react';
import {
  Announcements,
  DndContext,
  DragEndEvent,
  DragOverlay,
  DragStartEvent,
  PointerSensor,
  pointerWithin,
  useDraggable,
  useDroppable,
  useSensor,
  useSensors,
} from '@dnd-kit/core';
import { useMemo, useState } from 'react';
import { LuChevronLeft, LuChevronRight, LuPlus } from 'react-icons/lu';
import { CompletedWorkoutSummary } from '@/history/history.models';
import { startOfDay } from '@/plan/plan.models';
import { formatDate, useDateFormat } from '@/profile';
import {
  CalendarEntry,
  EntrySelection,
  PlanEntry,
  entryName,
  formatHoursMinutes,
  isMovable,
  weekdayNames,
} from './calendar.models';
import { EntryChip } from './EntryStatus';

export interface Month {
  year: number;
  /** 0 is January */
  month: number;
}

interface MonthViewProps {
  month: Month;
  onMonthChange: (month: Month) => void;
  /** The month's weeks, from `monthWeeks` */
  weeks: number[][];
  today: number;
  days: Map<number, CalendarEntry[]>;
  /** The rides in the weeks shown, for each week's total */
  rides: CompletedWorkoutSummary[];
  onSelect: (selection: EntrySelection) => void;
  onPlan: (day: number) => void;
  /** A plan dropped on another day (a local midnight) */
  onMove: (entry: PlanEntry, day: number) => void;
}

/** What a dragged entry carries, and what a day takes */
type DragData = { entry: PlanEntry };
type DropData = { day: number };

/**
 * A month, a row per week, with the time ridden in each week beside it. A plan not yet ridden can
 * be dragged to today or a later day.
 */
export const MonthView = ({
  month,
  onMonthChange,
  weeks,
  today,
  days,
  rides,
  onSelect,
  onPlan,
  onMove,
}: MonthViewProps) => {
  const weekdays = useMemo(weekdayNames, []);
  const dateFormat = useDateFormat();
  const [dragged, setDragged] = useState<PlanEntry | null>(null);
  const sensors = useSensors(
    // A few pixels first, so a click on an entry opens it.
    useSensor(PointerSensor, { activationConstraint: { distance: 4 } })
  );
  const entryOf = (data: unknown) => (data as DragData | undefined)?.entry;
  const dayOf = (data: unknown) => (data as DropData | undefined)?.day;
  const named = (data: unknown) => {
    const entry = entryOf(data);
    return entry ? entryName(entry) : 'The plan';
  };
  const dateOf = (data: unknown) => formatDate(new Date(dayOf(data) ?? 0), dateFormat);
  const announcements: Announcements = {
    onDragStart: ({ active }) => `Picked up ${named(active.data.current)}.`,
    onDragOver: ({ active, over }) =>
      over
        ? `${named(active.data.current)} is over ${dateOf(over.data.current)}.`
        : `${named(active.data.current)} is not over a day it can move to.`,
    onDragEnd: ({ active, over }) =>
      over
        ? `${named(active.data.current)} was moved to ${dateOf(over.data.current)}.`
        : `${named(active.data.current)} was put back.`,
    onDragCancel: ({ active }) => `${named(active.data.current)} was put back.`,
  };

  const onDragStart = ({ active }: DragStartEvent) =>
    setDragged(entryOf(active.data.current) ?? null);
  const onDragEnd = ({ active, over }: DragEndEvent) => {
    setDragged(null);
    const entry = entryOf(active.data.current);
    const day = dayOf(over?.data.current);
    if (entry && day !== undefined && day !== startOfDay(new Date(entry.at))) {
      onMove(entry, day);
    }
  };

  const shift = (months: number) => {
    const date = new Date(month.year, month.month + months, 1);
    onMonthChange({ year: date.getFullYear(), month: date.getMonth() });
  };
  const showToday = () => {
    const date = new Date(today);
    onMonthChange({ year: date.getFullYear(), month: date.getMonth() });
  };

  return (
    <Stack gap={4}>
      <Flex alignItems="center" gap={2}>
        <IconButton aria-label="Previous month" variant="ghost" size="sm" onClick={() => shift(-1)}>
          <LuChevronLeft />
        </IconButton>
        <IconButton aria-label="Next month" variant="ghost" size="sm" onClick={() => shift(1)}>
          <LuChevronRight />
        </IconButton>
        <Heading as="h2" size="lg" minWidth="12rem">
          {new Date(month.year, month.month, 1).toLocaleDateString(undefined, {
            month: 'long',
            year: 'numeric',
          })}
        </Heading>
        <Button variant="outline" size="sm" onClick={showToday}>
          Today
        </Button>
      </Flex>
      <DndContext
        sensors={sensors}
        collisionDetection={pointerWithin}
        accessibility={{
          announcements,
          screenReaderInstructions: {
            draggable: 'Drag the plan to another day, or open it to pick its day.',
          },
        }}
        onDragStart={onDragStart}
        onDragEnd={onDragEnd}
        onDragCancel={() => setDragged(null)}>
        <Grid
          templateColumns="repeat(7, minmax(0, 1fr)) 5rem"
          borderWidth="1px"
          borderRadius="md"
          overflow="hidden">
          {[...weekdays, 'Week'].map((name) => (
            <Text
              key={name}
              textStyle="xs"
              fontWeight="medium"
              color="fg.muted"
              textAlign="center"
              paddingY={2}
              bg="bg.subtle">
              {name}
            </Text>
          ))}
          {weeks.map((week) => (
            <Week
              key={week[0]}
              week={week}
              month={month.month}
              today={today}
              days={days}
              rides={rides}
              onSelect={onSelect}
              onPlan={onPlan}
            />
          ))}
        </Grid>
        <DragOverlay>
          {dragged && (
            <EntryChip entry={dragged} onSelect={() => {}} cursor="grabbing" shadow="md" />
          )}
        </DragOverlay>
      </DndContext>
    </Stack>
  );
};

type WeekProps = Pick<MonthViewProps, 'today' | 'days' | 'rides' | 'onSelect' | 'onPlan'> & {
  week: number[];
  month: number;
};

const Week = ({ week, month, today, days, rides, onSelect, onPlan }: WeekProps) => {
  const [start, end] = [week[0], startOfDay(new Date(week[6]), 1)];
  const ridden = rides.filter((ride) => ride.startedAt >= start && ride.startedAt < end);
  const totalMs = ridden.reduce((sum, ride) => sum + ride.workoutMs, 0);

  return (
    <>
      {week.map((day, weekday) => (
        <Day
          key={day}
          day={day}
          inMonth={new Date(day).getMonth() === month}
          isToday={day === today}
          isPast={day < today}
          isFirstColumn={weekday === 0}
          entries={days.get(day) ?? []}
          onSelect={onSelect}
          onPlan={onPlan}
        />
      ))}
      <Stack
        gap={0}
        padding={2}
        borderTopWidth="1px"
        borderInlineStartWidth="1px"
        bg="bg.subtle"
        textAlign="end">
        {ridden.length > 0 && (
          <>
            <Text textStyle="sm" fontWeight="medium">
              {formatHoursMinutes(totalMs)}
            </Text>
            <Text textStyle="xs" color="fg.muted">
              {ridden.length === 1 ? '1 ride' : `${ridden.length} rides`}
            </Text>
          </>
        )}
      </Stack>
    </>
  );
};

interface DayProps {
  day: number;
  inMonth: boolean;
  isToday: boolean;
  isPast: boolean;
  isFirstColumn: boolean;
  entries: CalendarEntry[];
  onSelect: (selection: EntrySelection) => void;
  onPlan: (day: number) => void;
}

const Day = ({
  day,
  inMonth,
  isToday,
  isPast,
  isFirstColumn,
  entries,
  onSelect,
  onPlan,
}: DayProps) => {
  const dateFormat = useDateFormat();
  const date = new Date(day);
  const { setNodeRef, isOver } = useDroppable({
    id: day,
    data: { day } satisfies DropData,
    // A plan isn't moved to a day that's over.
    disabled: isPast,
  });
  return (
    <Stack
      ref={setNodeRef}
      className="group"
      gap={1}
      minHeight="7.5rem"
      minWidth={0}
      padding={1.5}
      borderTopWidth="1px"
      borderInlineStartWidth={isFirstColumn ? 0 : '1px'}
      bg={isOver ? 'colorPalette.subtle' : inMonth ? undefined : 'bg.muted'}
      colorPalette="blue"
      outline={isOver ? '2px solid' : undefined}
      outlineColor="colorPalette.solid"
      outlineOffset="-2px">
      <Flex alignItems="center" justifyContent="space-between" minHeight={6}>
        {isToday ? (
          <Circle
            size={6}
            bg="colorPalette.solid"
            color="colorPalette.contrast"
            colorPalette="blue">
            <Text textStyle="xs" fontWeight="semibold">
              {date.getDate()}
            </Text>
          </Circle>
        ) : (
          <Text textStyle="xs" paddingX={1.5} color={inMonth ? 'fg' : 'fg.subtle'}>
            {date.getDate()}
          </Text>
        )}
        {!isPast && (
          <IconButton
            aria-label={`Plan a workout on ${formatDate(date, dateFormat)}`}
            size="2xs"
            variant="ghost"
            opacity={0}
            _groupHover={{ opacity: 1 }}
            _focusVisible={{ opacity: 1 }}
            onClick={() => onPlan(day)}>
            <LuPlus />
          </IconButton>
        )}
      </Flex>
      {entries.map((entry) => (
        <Box key={`${entry.kind}-${entry.id}`}>
          {isMovable(entry) ? (
            <DraggableEntry entry={entry} onSelect={() => onSelect(entry)} />
          ) : (
            <EntryChip entry={entry} onSelect={() => onSelect(entry)} />
          )}
        </Box>
      ))}
    </Stack>
  );
};

/** A plan that can be dragged to another day; it stays in place, faded, while its copy moves. */
const DraggableEntry = ({ entry, onSelect }: { entry: PlanEntry; onSelect: () => void }) => {
  const { setNodeRef, listeners, attributes, isDragging } = useDraggable({
    id: `plan-${entry.id}`,
    data: { entry } satisfies DragData,
  });
  return (
    <EntryChip
      ref={setNodeRef}
      entry={entry}
      onSelect={onSelect}
      {...attributes}
      {...listeners}
      cursor="grab"
      opacity={isDragging ? 0.4 : undefined}
    />
  );
};
