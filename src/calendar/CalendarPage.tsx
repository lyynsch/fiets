import { Button, HStack, SegmentGroup, Text, useBreakpointValue } from '@chakra-ui/react';
import { useMemo, useState } from 'react';
import { LuCalendarDays, LuList, LuPlus } from 'react-icons/lu';
import { errorMessage, showError } from '@/errors';
import { useCompletedWorkouts } from '@/history/useHistory';
import { SyncButton } from '@/intervals';
import { Page } from '@/layout';
import { startOfDay } from '@/plan/plan.models';
import { usePlannedWorkouts, useReschedulePlannedWorkout } from '@/plan/usePlannedWorkouts';
import { useStoredState } from '@/useStoredState';
import {
  EntrySelection,
  PlanEntry,
  calendarEntries,
  entriesByDay,
  findEntry,
  monthWeeks,
  moveToDay,
} from './calendar.models';
import { EntryDrawer } from './EntryDrawer';
import { ListView } from './ListView';
import { Month, MonthView } from './MonthView';
import { PlanDialog } from './PlanDialog';

type View = 'calendar' | 'list';
const isView = (value: string): value is View => value === 'calendar' || value === 'list';

/** How far ahead the list shows plans, and how many weeks back it adds each time, in days */
const LIST_DAYS_AHEAD = 28;
const LIST_WEEKS_STEP = 4;

/**
 * The plans and the rides together, as a month calendar or a list: plan a library workout for a
 * day, drag a plan to another day, and open a plan (ride, move, note, delete) or a ride (stats,
 * chart, ride again, delete).
 * A narrow window always shows the list.
 */
export const CalendarPage = () => {
  // Fixed while the page is open, so the query keys stay the same.
  const [today] = useState(() => startOfDay(new Date()));
  const [chosenView, setView] = useStoredState<View>('fiets.calendar.view', 'calendar', isView);
  const isNarrow = useBreakpointValue({ base: true, md: false }) ?? false;
  const view: View = isNarrow ? 'list' : chosenView;
  const [month, setMonth] = useState<Month>(() => ({
    year: new Date(today).getFullYear(),
    month: new Date(today).getMonth(),
  }));
  const [listWeeksBack, setListWeeksBack] = useState(LIST_WEEKS_STEP);
  const [selection, setSelection] = useState<EntrySelection | null>(null);
  const [planDay, setPlanDay] = useState<number | null>(null);

  const weeks = useMemo(() => monthWeeks(month.year, month.month), [month]);
  const [from, to] =
    view === 'calendar'
      ? [weeks[0][0], startOfDay(new Date(weeks[weeks.length - 1][6]), 1)]
      : [
          startOfDay(new Date(today), -listWeeksBack * 7),
          startOfDay(new Date(today), LIST_DAYS_AHEAD + 1),
        ];
  const plans = usePlannedWorkouts(from, to);
  const rides = useCompletedWorkouts(from, to);
  const entries = useMemo(
    () => calendarEntries(plans.data ?? [], rides.data ?? [], today),
    [plans.data, rides.data, today]
  );
  const days = useMemo(() => entriesByDay(entries), [entries]);
  const error = plans.error ?? rides.error;

  const selected = findEntry(entries, selection);
  const selectedPlan = selected?.kind === 'plan' ? selected : undefined;
  // A ride ridden for a plan shown is no entry of its own, so it is looked up among the rides,
  // then among the plans' (one ridden on a day outside the range, or the rides not loaded yet)
  const selectedRide =
    selection?.kind === 'ride'
      ? (rides.data ?? [])
          .concat((plans.data ?? []).flatMap((plan) => plan.rides))
          .find((ride) => ride.id === selection.id)
      : undefined;
  const select = ({ kind, id }: EntrySelection) => setSelection({ kind, id });
  const reschedule = useReschedulePlannedWorkout();
  const move = ({ plan }: PlanEntry, day: number) =>
    reschedule.mutate(
      { id: plan.id, plannedFor: moveToDay(plan.plannedFor, day) },
      { onError: (e) => showError('Failed to move the plan', e) }
    );

  const actions = (
    <HStack gap={3}>
      {!isNarrow && (
        <SegmentGroup.Root
          value={view}
          onValueChange={(e) => e.value && isView(e.value) && setView(e.value)}>
          <SegmentGroup.Indicator />
          <SegmentGroup.Items
            items={[
              {
                value: 'calendar',
                label: (
                  <HStack gap={2}>
                    <LuCalendarDays /> Calendar
                  </HStack>
                ),
              },
              {
                value: 'list',
                label: (
                  <HStack gap={2}>
                    <LuList /> List
                  </HStack>
                ),
              },
            ]}
          />
        </SegmentGroup.Root>
      )}
      <SyncButton />
      <Button onClick={() => setPlanDay(today)}>
        <LuPlus /> Plan workout
      </Button>
    </HStack>
  );

  return (
    <Page title="Calendar" actions={actions}>
      {error && <Text color="fg.error">{errorMessage(error)}</Text>}
      {view === 'calendar' ? (
        <MonthView
          month={month}
          onMonthChange={setMonth}
          weeks={weeks}
          today={today}
          days={days}
          rides={rides.data ?? []}
          onSelect={select}
          onPlan={setPlanDay}
          onMove={move}
        />
      ) : (
        <ListView
          today={today}
          entries={entries}
          onSelect={select}
          onShowEarlier={() => setListWeeksBack((weeksBack) => weeksBack + LIST_WEEKS_STEP)}
          isLoading={plans.isFetching || rides.isFetching}
        />
      )}
      <EntryDrawer
        selection={selection}
        plan={selectedPlan}
        ride={selectedRide}
        onSelect={select}
        onClose={() => setSelection(null)}
      />
      <PlanDialog day={planDay} onClose={() => setPlanDay(null)} />
    </Page>
  );
};
