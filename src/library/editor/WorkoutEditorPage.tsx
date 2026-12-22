import {
  Box,
  Button,
  CloseButton,
  Dialog,
  Field,
  Flex,
  Grid,
  HStack,
  Input,
  Portal,
  Skeleton,
  Stack,
  Stat,
  Text,
} from '@chakra-ui/react';
import { useMemo, useRef, useState } from 'react';
import { LuSave } from 'react-icons/lu';
import { useBlocker, useNavigate, useParams } from 'react-router-dom';
import { formatDuration } from '@/calendar/calendar.models';
import { errorMessage, showError } from '@/errors';
import { Page } from '@/layout';
import { asWorkoutBlock, totalDuration } from '@/workout/workoutBlocks.models';
import { WorkoutChart } from '@/workout/WorkoutChart';
import { useCreateWorkout, useUpdateWorkout, useWorkout } from '@/workout/useWorkoutLibrary';
import { BlockListEditor } from './BlockListEditor';
import { CategorySelect, TagsField } from './EditorInputs';
import {
  DraftBlock,
  WorkoutDraft,
  draftProblems,
  hasProblems,
  cuesByBlock,
  sameDraft,
  toBlocks,
  toCues,
  toDraftBlocks,
  toDraftCues,
} from './workoutEditor.models';

const EMPTY_DRAFT: WorkoutDraft = { name: '', category: null, tags: [], blocks: [], cues: [] };

/**
 * Makes a new workout (`/library/new`) or changes one in the library (`/library/:id/edit`):
 * its name, category and tags, and its blocks with their durations, powers in % of FTP and
 * cadences, in repeat groups or not. The chart above the blocks shows the workout as it will be ridden.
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
  const blocks = toDraftBlocks(workout.data.blocks.map(asWorkoutBlock));
  return (
    <Editor
      key={workoutId}
      id={workoutId}
      initial={{
        name: workout.data.name,
        category: workout.data.category,
        tags: workout.data.tags,
        blocks,
        cues: toDraftCues(workout.data.cues, blocks),
      }}
    />
  );
};

const Editor = ({ id, initial }: { id: number | null; initial: WorkoutDraft }) => {
  const navigate = useNavigate();
  const [draft, setDraft] = useState(initial);
  const [active, setActive] = useState<number | null>(null);
  // Set before leaving after a save, which the blocker reads at once.
  const saved = useRef(false);
  const create = useCreateWorkout();
  const update = useUpdateWorkout();
  const saving = create.isPending || update.isPending;

  const blocks = useMemo(() => toBlocks(draft.blocks), [draft.blocks]);
  const problems = useMemo(() => draftProblems(draft), [draft]);
  const cues = useMemo(() => cuesByBlock(draft.cues), [draft.cues]);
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
    const workout = {
      name: draft.name.trim(),
      blocks,
      cues: toCues(draft),
      category: draft.category,
      tags: draft.tags,
    };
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
        <Grid templateColumns={{ base: '1fr', md: '2fr 1fr' }} gap={4} maxWidth="3xl">
          <Field.Root invalid={triedToSave && problems.name !== undefined}>
            <Field.Label>Name</Field.Label>
            <Input
              value={draft.name}
              placeholder="e.g. Sweet spot 3 × 10"
              onChange={(e) => setDraft({ ...draft, name: e.target.value })}
              autoFocus={id === null}
            />
            <Field.ErrorText>{problems.name}</Field.ErrorText>
          </Field.Root>
          <CategorySelect
            value={draft.category}
            onChange={(category) => setDraft({ ...draft, category })}
          />
          <Box gridColumn="1 / -1">
            <TagsField value={draft.tags} onChange={(tags) => setDraft({ ...draft, tags })} />
          </Box>
        </Grid>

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
          <Text textStyle="xs" color="fg.muted">
            Powers are in % of FTP.
          </Text>
        </Flex>

        <Box position="sticky" top={0} zIndex="sticky" bg="bg" paddingY={2}>
          <WorkoutChart
            blocks={blocks}
            highlighted={active}
            onSelectBlock={showBlock}
            height="48"
          />
        </Box>

        <BlockListEditor
          blocks={draft.blocks}
          cues={cues}
          onChange={setBlocks}
          problems={triedToSave ? problems.blocks : {}}
          onActive={setActive}
          active={active}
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
