import {
  Box,
  Button,
  Card,
  EmptyState,
  Grid,
  Heading,
  HStack,
  Icon,
  SegmentGroup,
  SimpleGrid,
  Skeleton,
  Stack,
  Tabs,
  Text,
} from '@chakra-ui/react';
import { ReactNode, useCallback, useEffect, useState } from 'react';
import {
  LuClock,
  LuLayoutGrid,
  LuLibrary,
  LuList,
  LuPlus,
  LuSearchX,
  LuUpload,
} from 'react-icons/lu';
import { useNavigate, useSearchParams } from 'react-router-dom';
import { PlanDialog } from '@/calendar/PlanDialog';
import { formatDuration } from '@/calendar/calendar.models';
import { errorMessage } from '@/errors';
import { Page } from '@/layout';
import { startOfDay } from '@/plan/plan.models';
import { useStoredState } from '@/useStoredState';
import { WorkoutSummary } from '@/workout/workoutLibrary.models';
import { StoredWorkoutProfile } from '@/workout/WorkoutProfile';
import { useImportWorkoutFile, useWorkouts } from '@/workout/useWorkoutLibrary';
import { LibraryFilterBar } from './LibraryFilterBar';
import {
  LibraryFilters,
  NO_FILTERS,
  allTags,
  filterWorkouts,
  groupByCategory,
} from './library.models';
import { BuiltInChoice, BuiltInDrawer } from './BuiltInDrawer';
import { BuiltInWorkouts } from './BuiltInWorkouts';
import { WorkoutDrawer } from './WorkoutDrawer';
import { WorkoutLabels } from './WorkoutLabels';

type View = 'grid' | 'list';
const isView = (value: string): value is View => value === 'grid' || value === 'list';

/** The rider's own workouts, or the ones that come with Fiets */
type Tab = 'mine' | 'builtIn';
const isTab = (value: string): value is Tab => value === 'mine' || value === 'builtIn';

type Grouping = 'none' | 'category';
const isGrouping = (value: string): value is Grouping => value === 'none' || value === 'category';

/** As many columns as fit, none narrower than this */
const CARD_MIN_WIDTH = '15rem';
/** Columns that stay when there are few cards, so one card isn't as wide as the page */
const CARD_COLUMNS = `repeat(auto-fill, minmax(${CARD_MIN_WIDTH}, 1fr))`;

/**
 * The library, in two tabs (the one shown remembered). The rider's workouts, by name, as cards
 * or a list: each one's name, category, tags, duration and power profile. Search them by name,
 * filter them by category, duration and tags, or group them by category (remembered, the
 * filters are not). Open one for its blocks, to ride, plan, edit, rename or delete it; make a
 * new one or import a workout file. And the workouts that come with Fiets, by zone, each made
 * at the length picked. `/library?workout=<id>` opens that workout (where the editor returns).
 */
export const LibraryPage = () => {
  const workouts = useWorkouts();
  const [tab, setTab] = useStoredState<Tab>('fiets.library.tab', 'mine', isTab);
  const [openBuiltIn, setOpenBuiltIn] = useState<string | null>(null);
  const [planBuiltIn, setPlanBuiltIn] = useState<BuiltInChoice | null>(null);
  const [view, setView] = useStoredState<View>('fiets.library.view', 'grid', isView);
  const [grouping, setGrouping] = useStoredState<Grouping>(
    'fiets.library.grouping',
    'none',
    isGrouping
  );
  const [filters, setFilters] = useState<LibraryFilters>(NO_FILTERS);
  const navigate = useNavigate();
  const [searchParams, setSearchParams] = useSearchParams();
  const [openId, setOpenId] = useState<number | null>(() => {
    const id = searchParams.get('workout');
    return id === null ? null : Number(id);
  });
  useEffect(() => {
    // Once: a reload doesn't open it again.
    if (searchParams.has('workout')) {
      setSearchParams({}, { replace: true });
      setTab('mine');
    }
  }, [searchParams, setSearchParams, setTab]);
  const [planWorkoutId, setPlanWorkoutId] = useState<number | null>(null);
  const importWorkout = useImportWorkoutFile(
    useCallback((workout: WorkoutSummary) => setOpenId(workout.id), [])
  );

  const actions = (
    <HStack gap={2} wrap="wrap">
      <SegmentGroup.Root
        hidden={tab !== 'mine'}
        value={view}
        onValueChange={(e) => e.value && isView(e.value) && setView(e.value)}>
        <SegmentGroup.Indicator />
        <SegmentGroup.Items
          items={[
            { value: 'grid', label: <ViewLabel icon={<LuLayoutGrid />} label="Grid" /> },
            { value: 'list', label: <ViewLabel icon={<LuList />} label="List" /> },
          ]}
        />
      </SegmentGroup.Root>
      <Button
        variant="outline"
        onClick={importWorkout.importFile}
        loading={importWorkout.isPending}>
        <LuUpload /> Import
      </Button>
      <Button onClick={() => navigate('/library/new')}>
        <LuPlus /> New workout
      </Button>
    </HStack>
  );

  const content = () => {
    if (workouts.isPending) {
      return (
        <SimpleGrid minChildWidth={CARD_MIN_WIDTH} gap={4} aria-busy="true">
          {Array.from({ length: 3 }, (_, i) => (
            <Skeleton key={i} height="32" borderRadius="l3" />
          ))}
        </SimpleGrid>
      );
    }
    if (workouts.isError) {
      return (
        <Text color="fg.error">
          The workouts could not be loaded. {errorMessage(workouts.error)}
        </Text>
      );
    }
    if (workouts.data.length === 0) {
      return <EmptyLibrary onBrowse={() => setTab('builtIn')} />;
    }
    const shown = filterWorkouts(workouts.data, filters);
    const list = (items: WorkoutSummary[]) => (
      <WorkoutList view={view} workouts={items} onOpen={setOpenId} />
    );
    return (
      <Stack gap={6}>
        <LibraryFilterBar
          filters={filters}
          onChange={setFilters}
          tags={allTags(workouts.data)}
          shown={shown.length}
          total={workouts.data.length}
          grouped={grouping === 'category'}
          onGroupedChange={(grouped) => setGrouping(grouped ? 'category' : 'none')}
        />
        {shown.length === 0 ? (
          <NoMatches onClear={() => setFilters(NO_FILTERS)} />
        ) : grouping === 'category' ? (
          groupByCategory(shown).map((group) => (
            <Stack as="section" key={group.label} gap={3}>
              <Heading as="h2" size="md">
                {group.label}{' '}
                <Text as="span" color="fg.muted" fontWeight="normal">
                  {group.workouts.length}
                </Text>
              </Heading>
              {list(group.workouts)}
            </Stack>
          ))
        ) : (
          list(shown)
        )}
      </Stack>
    );
  };

  return (
    <Page title="Library" actions={actions}>
      <Tabs.Root value={tab} onValueChange={(e) => isTab(e.value) && setTab(e.value)}>
        <Tabs.List>
          <Tabs.Trigger value="mine">My workouts</Tabs.Trigger>
          <Tabs.Trigger value="builtIn">Fiets workouts</Tabs.Trigger>
        </Tabs.List>
        <Tabs.Content value="mine">{content()}</Tabs.Content>
        <Tabs.Content value="builtIn">
          <BuiltInWorkouts onOpen={setOpenBuiltIn} />
        </Tabs.Content>
      </Tabs.Root>
      <BuiltInDrawer
        builtInId={openBuiltIn}
        onPlan={(choice) => {
          setOpenBuiltIn(null);
          setPlanBuiltIn(choice);
        }}
        onShowSaved={(id) => {
          setOpenBuiltIn(null);
          setTab('mine');
          setOpenId(id);
        }}
        onClose={() => setOpenBuiltIn(null)}
      />
      <PlanDialog
        day={planBuiltIn === null ? null : startOfDay(new Date())}
        builtIn={planBuiltIn ?? undefined}
        onClose={() => setPlanBuiltIn(null)}
      />
      <WorkoutDrawer
        id={openId}
        onPlan={(id) => {
          setOpenId(null);
          setPlanWorkoutId(id);
        }}
        onClose={() => setOpenId(null)}
      />
      <PlanDialog
        day={planWorkoutId === null ? null : startOfDay(new Date())}
        workoutId={planWorkoutId ?? undefined}
        onClose={() => setPlanWorkoutId(null)}
      />
    </Page>
  );
};

const WorkoutList = ({
  view,
  workouts,
  onOpen,
}: {
  view: View;
  workouts: WorkoutSummary[];
  onOpen: (id: number) => void;
}) => {
  const Item = view === 'grid' ? WorkoutCard : WorkoutRow;
  const items = workouts.map((workout) => (
    <Box as="li" key={workout.id}>
      <Item workout={workout} onOpen={() => onOpen(workout.id)} />
    </Box>
  ));
  return view === 'grid' ? (
    <Grid as="ul" templateColumns={CARD_COLUMNS} gap={4} listStyle="none">
      {items}
    </Grid>
  ) : (
    <Stack as="ul" gap={0} listStyle="none" borderWidth="1px" borderRadius="l3" overflow="hidden">
      {items}
    </Stack>
  );
};

const ViewLabel = ({ icon, label }: { icon: ReactNode; label: string }) => (
  <HStack gap={2}>
    {icon} {label}
  </HStack>
);

interface ItemProps {
  workout: WorkoutSummary;
  onOpen: () => void;
}

const WorkoutCard = ({ workout, onOpen }: ItemProps) => (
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
          <Card.Title lineClamp={2} title={workout.name}>
            {workout.name}
          </Card.Title>
          <Duration ms={workout.durationMs} />
          <WorkoutLabels category={workout.category} tags={workout.tags} limit={3} paddingTop={1} />
        </Stack>
        <StoredWorkoutProfile workoutId={workout.id} height="12" />
      </Card.Body>
    </button>
  </Card.Root>
);

const WorkoutRow = ({ workout, onOpen }: ItemProps) => (
  <HStack
    asChild
    width="full"
    gap={4}
    paddingX={4}
    paddingY={3}
    textAlign="start"
    cursor="pointer"
    borderBottomWidth="1px"
    _hover={{ bg: 'bg.muted' }}
    focusRing="inside"
    css={{ 'li:last-child > &': { borderBottomWidth: 0 } }}>
    <button type="button" onClick={onOpen}>
      <Text flex={1} fontWeight="medium" truncate title={workout.name}>
        {workout.name}
      </Text>
      <WorkoutLabels category={workout.category} tags={workout.tags} limit={2} hideTagsBelow="md" />
      <StoredWorkoutProfile workoutId={workout.id} width="40" height="6" hideBelow="md" />
      <Box minWidth="16" textAlign="end">
        <Duration ms={workout.durationMs} />
      </Box>
    </button>
  </HStack>
);

const Duration = ({ ms }: { ms: number }) => (
  <HStack gap={1.5} color="fg.muted" textStyle="sm" justifyContent="inherit">
    <Icon as={LuClock} aria-hidden />
    <Text as="span">
      <Text as="span" srOnly>
        Duration{' '}
      </Text>
      {formatDuration(ms)}
    </Text>
  </HStack>
);

const NoMatches = ({ onClear }: { onClear: () => void }) => (
  <EmptyState.Root>
    <EmptyState.Content>
      <EmptyState.Indicator>
        <LuSearchX />
      </EmptyState.Indicator>
      <EmptyState.Title>No workouts match</EmptyState.Title>
      <EmptyState.Description>Try another search or fewer filters.</EmptyState.Description>
      <Button variant="outline" onClick={onClear}>
        Clear filters
      </Button>
    </EmptyState.Content>
  </EmptyState.Root>
);

const EmptyLibrary = ({ onBrowse }: { onBrowse: () => void }) => (
  <EmptyState.Root>
    <EmptyState.Content>
      <EmptyState.Indicator>
        <LuLibrary />
      </EmptyState.Indicator>
      <EmptyState.Title>No workouts yet</EmptyState.Title>
      <EmptyState.Description>
        Start from one that comes with Fiets, make a workout with New workout, or import a workout
        file (.zwo, .mrc, .erg or .fit).
      </EmptyState.Description>
      <Button variant="outline" onClick={onBrowse}>
        Browse Fiets workouts
      </Button>
    </EmptyState.Content>
  </EmptyState.Root>
);
