import {
  Box,
  Button,
  Card,
  EmptyState,
  HStack,
  Icon,
  SegmentGroup,
  SimpleGrid,
  Skeleton,
  Stack,
  Text,
} from '@chakra-ui/react';
import { ComponentProps, ReactNode, useCallback, useEffect, useMemo, useState } from 'react';
import { LuClock, LuLayoutGrid, LuLibrary, LuList, LuPlus, LuUpload } from 'react-icons/lu';
import { useNavigate, useSearchParams } from 'react-router-dom';
import { PlanDialog } from '@/calendar/PlanDialog';
import { formatDuration } from '@/calendar/calendar.models';
import { errorMessage } from '@/errors';
import { Page } from '@/layout';
import { startOfDay } from '@/plan/plan.models';
import { useStoredState } from '@/useStoredState';
import { asWorkoutBlock } from '@/workout/workoutBlocks.models';
import { WorkoutSummary } from '@/workout/workoutLibrary.models';
import { WorkoutProfile } from '@/workout/WorkoutProfile';
import { useImportWorkoutFile, useWorkout, useWorkouts } from '@/workout/useWorkoutLibrary';
import { WorkoutDrawer } from './WorkoutDrawer';

type View = 'grid' | 'list';
const isView = (value: string): value is View => value === 'grid' || value === 'list';

/** As many columns as fit, none narrower than this */
const CARD_MIN_WIDTH = '15rem';

/**
 * The workouts in the library, by name, as cards or a list: each one's name, duration and power
 * profile. Open one for its blocks, to ride, plan, edit, rename or delete it; make a new one or
 * import a workout file. `/library?workout=<id>` opens that workout (where the editor returns).
 */
export const LibraryPage = () => {
  const workouts = useWorkouts();
  const [view, setView] = useStoredState<View>('velo.library.view', 'grid', isView);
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
    }
  }, [searchParams, setSearchParams]);
  const [planWorkoutId, setPlanWorkoutId] = useState<number | null>(null);
  const importWorkout = useImportWorkoutFile(
    useCallback((workout: WorkoutSummary) => setOpenId(workout.id), [])
  );

  const actions = (
    <HStack gap={2}>
      <SegmentGroup.Root
        size="sm"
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
        size="sm"
        variant="outline"
        onClick={importWorkout.importFile}
        loading={importWorkout.isPending}>
        <LuUpload /> Import
      </Button>
      <Button size="sm" onClick={() => navigate('/library/new')}>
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
      return <EmptyLibrary />;
    }
    const Item = view === 'grid' ? WorkoutCard : WorkoutRow;
    const items = workouts.data.map((workout) => (
      <Box as="li" key={workout.id}>
        <Item workout={workout} onOpen={() => setOpenId(workout.id)} />
      </Box>
    ));
    return view === 'grid' ? (
      <SimpleGrid as="ul" minChildWidth={CARD_MIN_WIDTH} gap={4} listStyle="none">
        {items}
      </SimpleGrid>
    ) : (
      <Stack as="ul" gap={0} listStyle="none" borderWidth="1px" borderRadius="l3" overflow="hidden">
        {items}
      </Stack>
    );
  };

  return (
    <Page title="Library" actions={actions}>
      {content()}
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
        </Stack>
        <Profile workoutId={workout.id} height="12" />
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
      <Profile workoutId={workout.id} width="40" height="6" hideBelow="sm" />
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

/** A workout's power profile, loaded on its own: the list has no blocks. */
const Profile = ({
  workoutId,
  ...boxProps
}: { workoutId: number } & Omit<ComponentProps<typeof WorkoutProfile>, 'blocks'>) => {
  const workout = useWorkout(workoutId);
  const blocks = useMemo(() => workout.data?.blocks.map(asWorkoutBlock), [workout.data]);
  if (workout.isPending) {
    return <Skeleton {...boxProps} />;
  }
  // A workout that can't be read still has its name and duration; it just has no profile.
  return blocks ? <WorkoutProfile blocks={blocks} {...boxProps} /> : <Box {...boxProps} />;
};

const EmptyLibrary = () => (
  <EmptyState.Root>
    <EmptyState.Content>
      <EmptyState.Indicator>
        <LuLibrary />
      </EmptyState.Indicator>
      <EmptyState.Title>No workouts yet</EmptyState.Title>
      <EmptyState.Description>
        Make a workout with New workout, or import a workout file (.zwo).
      </EmptyState.Description>
    </EmptyState.Content>
  </EmptyState.Root>
);
