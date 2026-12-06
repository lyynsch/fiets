import { Box, Button, Flex, Heading, Stack, Text } from '@chakra-ui/react';
import { ReactNode } from 'react';
import { useNavigate } from 'react-router-dom';
import { startOfDay } from '@/plan/plan.models';
import { formatDayWithWeekday, useDateFormat } from '@/profile';
import { StoredWorkoutProfile } from '@/workout/WorkoutProfile';
import {
  CalendarEntry,
  EntrySelection,
  entryName,
  entryStatus,
  entryWorkoutId,
  formatDuration,
} from './calendar.models';
import { StatusBadge, StatusIcon } from './EntryStatus';

interface ListViewProps {
  today: number;
  /** The earliest first */
  entries: CalendarEntry[];
  onSelect: (selection: EntrySelection) => void;
  onShowEarlier: () => void;
  isLoading: boolean;
}

/**
 * The entries from today outwards: what's coming up, today, and what's been, the latest first;
 * each with its workout's power profile.
 */
export const ListView = ({ today, entries, onSelect, onShowEarlier, isLoading }: ListViewProps) => {
  const tomorrow = startOfDay(new Date(today), 1);
  const upcoming = entries.filter((entry) => entry.at >= tomorrow);
  const todays = entries.filter((entry) => entry.at >= today && entry.at < tomorrow);
  const past = entries.filter((entry) => entry.at < today).reverse();

  return (
    <Stack gap={8}>
      <Section title="Upcoming" entries={upcoming} empty="Nothing planned." onSelect={onSelect} />
      <Section title="Today" entries={todays} empty="Nothing today." onSelect={onSelect} />
      <Section title="Past" entries={past} empty="Nothing earlier." onSelect={onSelect}>
        <Box>
          <Button variant="outline" size="sm" onClick={onShowEarlier} loading={isLoading}>
            Show earlier
          </Button>
        </Box>
      </Section>
    </Stack>
  );
};

interface SectionProps {
  title: string;
  entries: CalendarEntry[];
  empty: string;
  onSelect: (selection: EntrySelection) => void;
  children?: ReactNode;
}

const Section = ({ title, entries, empty, onSelect, children }: SectionProps) => (
  <Stack as="section" gap={2}>
    <Heading as="h2" size="md">
      {title}
    </Heading>
    {entries.length === 0 && <Text color="fg.muted">{empty}</Text>}
    <Stack gap={0}>
      {entries.map((entry) => (
        <EntryRow
          key={`${entry.kind}-${entry.id}`}
          entry={entry}
          onSelect={() => onSelect(entry)}
        />
      ))}
    </Stack>
    {children}
  </Stack>
);

/** A done plan's time ridden, a plan's note, or a ride's time and how it ended */
const entryDetail = (entry: CalendarEntry): string => {
  if (entry.kind === 'ride') {
    const ended = entry.ride.end === 'finished' ? '' : ` · ${entry.ride.end}`;
    return `${formatDuration(entry.ride.workoutMs)}${ended}`;
  }
  const ridden = entry.plan.rides.reduce((sum, ride) => sum + ride.workoutMs, 0);
  const parts = [ridden > 0 && formatDuration(ridden), entry.plan.note];
  return parts.filter(Boolean).join(' · ');
};

const EntryRow = ({ entry, onSelect }: { entry: CalendarEntry; onSelect: () => void }) => {
  const navigate = useNavigate();
  const dateFormat = useDateFormat();
  const status = entryStatus(entry);
  const workoutId = entryWorkoutId(entry);
  const canRide = entry.kind === 'plan' && entry.status !== 'done' && entry.plan.workoutId !== null;

  return (
    <Flex alignItems="center" gap={3} borderBottomWidth="1px" paddingY={1}>
      {/* A narrow window shows the day above the workout, which needs the row's width. */}
      <Button
        variant="ghost"
        flex={1}
        minWidth={0}
        height="auto"
        minHeight={10}
        paddingY={{ base: 2, md: 0 }}
        justifyContent="flex-start"
        onClick={onSelect}>
        <Flex
          direction={{ base: 'column', md: 'row' }}
          alignItems={{ base: 'stretch', md: 'center' }}
          gap={{ base: 1, md: 3 }}
          flex={1}
          minWidth={0}>
          <Text
            width={{ md: '9rem' }}
            flexShrink={0}
            textAlign="start"
            color="fg.muted"
            fontWeight="normal">
            {formatDayWithWeekday(new Date(entry.at), dateFormat)}
          </Text>
          <Flex alignItems="center" gap={3} flex={1} minWidth={0}>
            <StatusIcon status={status} />
            <Text truncate>{entryName(entry)}</Text>
            <Text truncate flex={1} textAlign="start" color="fg.muted" fontWeight="normal">
              {entryDetail(entry)}
            </Text>
          </Flex>
          {/* Under the workout in a narrow window, beside it otherwise. */}
          {workoutId !== null && (
            <StoredWorkoutProfile
              workoutId={workoutId}
              width={{ base: 'full', md: '10rem' }}
              height={{ base: 5, md: 6 }}
              flexShrink={0}
              borderRadius="xs"
              overflow="hidden"
              aria-hidden
            />
          )}
        </Flex>
      </Button>
      {/* As wide as the widest badge, so the profiles line up. */}
      <Box width="4.25rem" flexShrink={0}>
        <StatusBadge status={status} />
      </Box>
      <Box width="4.5rem">
        {canRide && (
          <Button size="sm" variant="outline" onClick={() => navigate(`/workout?plan=${entry.id}`)}>
            Ride
          </Button>
        )}
      </Box>
    </Flex>
  );
};
