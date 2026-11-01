import {
  Box,
  Button,
  CloseButton,
  Dialog,
  Field,
  Flex,
  HStack,
  Input,
  Link,
  Portal,
  SegmentGroup,
  Skeleton,
  Stack,
  Stat,
  Text,
} from '@chakra-ui/react';
import { useMemo, useRef, useState } from 'react';
import { LuSave } from 'react-icons/lu';
import { Link as RouterLink, useBlocker, useNavigate, useParams } from 'react-router-dom';
import { formatDuration } from '@/calendar/calendar.models';
import { errorMessage, showError } from '@/errors';
import { Page } from '@/layout';
import { useUserProfile } from '@/profile';
import { asWorkoutBlock, totalDuration } from '@/workout/workoutBlocks.models';
import { WorkoutChart } from '@/workout/WorkoutChart';
import { useCreateWorkout, useUpdateWorkout, useWorkout } from '@/workout/useWorkoutLibrary';
import { BlockListEditor } from './BlockListEditor';
import {
  DraftBlock,
  PowerUnit,
  WorkoutDraft,
  draftProblems,
  hasProblems,
  sameDraft,
  toBlocks,
  toDraftBlocks,
} from './workoutEditor.models';

/** The FTP powers are shown at when the profile has none */
const ASSUMED_FTP = 200;

const EMPTY_DRAFT: WorkoutDraft = { name: '', blocks: [] };

/**
 * Makes a new workout (`/library/new`) or changes one in the library (`/library/:id/edit`):
 * its name, and its blocks with their durations, powers and cadences, in repeat groups or not.
 * The chart above the blocks shows the workout as it will be ridden.
 */
export const WorkoutEditorPage = () => {
  const { id } = useParams();
  const workoutId = id === undefined ? null : Number(id);
  const workout = useWorkout(workoutId);

  if (workoutId === null) {
    return <Editor id={null} initial={EMPTY_DRAFT} />;
  }
  if (workout.isPending) {
    return (
      <Page title="Edit workout">
        <Stack gap={4}>
          <Skeleton height="10" />
          <Skeleton height="48" />
          <Skeleton height="32" />
        </Stack>
      </Page>
    );
  }
  if (workout.isError) {
    return (
      <Page title="Edit workout">
        <Text color="fg.error">The workout could not be loaded. {errorMessage(workout.error)}</Text>
      </Page>
    );
  }
  return (
    <Editor
      key={workoutId}
      id={workoutId}
      initial={{
        name: workout.data.name,
        blocks: toDraftBlocks(workout.data.blocks.map(asWorkoutBlock)),
      }}
    />
  );
};

const Editor = ({ id, initial }: { id: number | null; initial: WorkoutDraft }) => {
  const navigate = useNavigate();
  const profileFtp = useUserProfile().data?.ftp ?? null;
  const ftp = profileFtp ?? ASSUMED_FTP;
  // Until chosen: watts at the rider's FTP, % when there is none (watts at an assumed FTP mean
  // little). The profile may load after the page.
  const [chosenUnit, setUnit] = useState<PowerUnit | null>(null);
  const unit = chosenUnit ?? (profileFtp === null ? 'percent' : 'watts');
  const [draft, setDraft] = useState(initial);
  const [active, setActive] = useState<number | null>(null);
  // Set before leaving after a save, which the blocker reads at once.
  const saved = useRef(false);
  const create = useCreateWorkout();
  const update = useUpdateWorkout();
  const saving = create.isPending || update.isPending;

  const blocks = useMemo(() => toBlocks(draft.blocks), [draft.blocks]);
  const problems = useMemo(() => draftProblems(draft), [draft]);
  const [triedToSave, setTriedToSave] = useState(false);
  const dirty = !sameDraft(draft, initial);
  const blocker = useBlocker(
    ({ currentLocation, nextLocation }) =>
      dirty && !saved.current && currentLocation.pathname !== nextLocation.pathname
  );

  const setBlocks = (next: DraftBlock[]) => setDraft((current) => ({ ...current, blocks: next }));

  const save = () => {
    setTriedToSave(true);
    if (hasProblems(problems)) {
      return;
    }
    const onSuccess = (summary: { id: number }) => {
      saved.current = true;
      navigate(`/library?workout=${summary.id}`);
    };
    const onError = (e: unknown) => showError('Failed to save the workout', e);
    const workout = { name: draft.name.trim(), blocks };
    if (id === null) {
      create.mutate(workout, { onSuccess, onError });
    } else {
      update.mutate({ id, ...workout }, { onSuccess, onError });
    }
  };

  const showBlock = (index: number) => {
    const block = draft.blocks[index];
    const element = block && document.getElementById(`block-${block.key}`);
    element?.scrollIntoView({ behavior: 'smooth', block: 'center' });
    element?.focus({ preventScroll: true });
  };

  const actions = (
    <HStack gap={2}>
      <Button variant="outline" onClick={() => navigate(-1)}>
        Cancel
      </Button>
      <Button onClick={save} loading={saving}>
        <LuSave /> Save
      </Button>
    </HStack>
  );

  return (
    <Page title={id === null ? 'New workout' : 'Edit workout'} actions={actions}>
      <Stack gap={6}>
        <Field.Root invalid={triedToSave && problems.name !== undefined} maxWidth="lg">
          <Field.Label>Name</Field.Label>
          <Input
            value={draft.name}
            placeholder="e.g. Sweet spot 3 × 10"
            onChange={(e) => setDraft({ ...draft, name: e.target.value })}
            autoFocus={id === null}
          />
          <Field.ErrorText>{problems.name}</Field.ErrorText>
        </Field.Root>

        <Flex gap={8} wrap="wrap" alignItems="end" justifyContent="space-between">
          <Flex gap={8}>
            <Stat.Root>
              <Stat.Label>Duration</Stat.Label>
              <Stat.ValueText>{formatDuration(totalDuration(blocks))}</Stat.ValueText>
            </Stat.Root>
            <Stat.Root>
              <Stat.Label>Blocks</Stat.Label>
              <Stat.ValueText>{blocks.length}</Stat.ValueText>
            </Stat.Root>
          </Flex>
          <Stack gap={1} alignItems="end">
            <SegmentGroup.Root
              size="sm"
              value={unit}
              onValueChange={(e) => setUnit(e.value === 'percent' ? 'percent' : 'watts')}
              aria-label="Enter powers in">
              <SegmentGroup.Indicator />
              <SegmentGroup.Items
                items={[
                  { value: 'watts', label: 'Watts' },
                  { value: 'percent', label: '% of FTP' },
                ]}
              />
            </SegmentGroup.Root>
            <Text textStyle="xs" color="fg.muted">
              {profileFtp === null ? (
                <>
                  At an FTP of {ASSUMED_FTP} W.{' '}
                  <Link asChild colorPalette="blue">
                    <RouterLink to="/profile">Set your FTP</RouterLink>
                  </Link>
                </>
              ) : (
                `At your FTP of ${ftp} W. Powers are kept as % of FTP.`
              )}
            </Text>
          </Stack>
        </Flex>

        <Box position="sticky" top={0} zIndex="sticky" bg="bg" paddingY={2}>
          <WorkoutChart
            blocks={blocks}
            ftp={ftp}
            highlighted={active}
            onSelectBlock={showBlock}
            height="48"
          />
        </Box>

        <BlockListEditor
          blocks={draft.blocks}
          onChange={setBlocks}
          problems={triedToSave ? problems.blocks : {}}
          onActive={setActive}
          active={active}
          unit={unit}
          ftp={ftp}
        />
        {triedToSave && hasProblems(problems) && (
          <Text color="fg.error">
            {problems.workout ?? 'Fix the marked fields to save the workout.'}
          </Text>
        )}
      </Stack>
      <LeaveDialog
        open={blocker.state === 'blocked'}
        onStay={() => blocker.reset?.()}
        onLeave={() => blocker.proceed?.()}
      />
    </Page>
  );
};

/** Asks before leaving with unsaved changes. */
const LeaveDialog = ({
  open,
  onStay,
  onLeave,
}: {
  open: boolean;
  onStay: () => void;
  onLeave: () => void;
}) => (
  <Dialog.Root role="alertdialog" size="sm" open={open} onOpenChange={(e) => !e.open && onStay()}>
    <Portal>
      <Dialog.Backdrop />
      <Dialog.Positioner>
        <Dialog.Content>
          <Dialog.Header>
            <Dialog.Title>Leave without saving?</Dialog.Title>
          </Dialog.Header>
          <Dialog.Body>
            <Text>The changes to this workout are lost.</Text>
          </Dialog.Body>
          <Dialog.Footer>
            <Button variant="outline" onClick={onStay}>
              Keep editing
            </Button>
            <Button colorPalette="red" onClick={onLeave}>
              Leave
            </Button>
          </Dialog.Footer>
          <Dialog.CloseTrigger asChild>
            <CloseButton size="sm" />
          </Dialog.CloseTrigger>
        </Dialog.Content>
      </Dialog.Positioner>
    </Portal>
  </Dialog.Root>
);
