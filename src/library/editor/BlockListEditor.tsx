import {
  Badge,
  Box,
  Button,
  Card,
  Flex,
  HStack,
  IconButton,
  Menu,
  NativeSelect,
  Portal,
  Stack,
  Text,
} from '@chakra-ui/react';
import {
  Announcements,
  DndContext,
  DragEndEvent,
  Modifier,
  PointerSensor,
  closestCorners,
  useSensor,
  useSensors,
} from '@dnd-kit/core';
import {
  SortableContext,
  arrayMove,
  useSortable,
  verticalListSortingStrategy,
} from '@dnd-kit/sortable';
import { CSS } from '@dnd-kit/utilities';
import { ReactNode } from 'react';
import {
  LuArrowDown,
  LuArrowUp,
  LuChevronDown,
  LuGripVertical,
  LuPlus,
  LuRepeat,
  LuTrash2,
} from 'react-icons/lu';
import { formatDuration } from '@/calendar/calendar.models';
import { WorkoutStepType, blockDuration } from '@/workout/workoutBlocks.models';
import { zoneColor } from '@/workout/workoutProfile.models';
import { CueLines } from '@/workout/CueLines';
import {
  CadenceInput,
  DurationInput,
  PowerInput,
  RepeatInput,
  ResistanceInput,
} from './EditorInputs';
import {
  DraftBlock,
  DraftCue,
  DraftGroup,
  DraftStep,
  STEP_TYPES,
  changeType,
  move,
  newGroup,
  newStep,
  removeAt,
  replaceAt,
  toBlocks,
} from './workoutEditor.models';

interface BlockListEditorProps<B extends DraftBlock> {
  blocks: B[];
  onChange: (blocks: B[]) => void;
  /** Each block's problem, by key */
  problems: Record<string, string>;
  /** Top-level only: repeat groups can be added, and the hovered block is reported */
  onActive?: (index: number | null) => void;
  /** Top-level only: the block the chart highlights */
  active?: number | null;
  /** The number before each block's own, e.g. "2." inside the group at 2 */
  prefix?: string;
  /** Top-level only: each block's cues, by key, shown under it */
  cues?: Record<string, DraftCue[]>;
}

/**
 * The blocks in order, each one changed in place: its type, duration, power and cadence. Each
 * can be dragged by its handle or moved one place with the arrows, or deleted at once (the
 * draft is only saved with the workout); new ones are added at the end. The top-level list also
 * holds repeat groups, which hold a list of their own (without groups).
 */
export const BlockListEditor = <B extends DraftBlock>({
  blocks,
  onChange,
  problems,
  onActive,
  active = null,
  prefix = '',
  cues = {},
}: BlockListEditorProps<B>) => {
  const allowGroups = prefix === '';
  const add = (block: DraftBlock) => onChange([...blocks, block as B]);
  const sensors = useSensors(
    // A few pixels first, so a click on the handle isn't a drag.
    useSensor(PointerSensor, { activationConstraint: { distance: 4 } })
  );
  const keys = blocks.map((block) => block.key);
  const numberOf = (key: string | number) => `${prefix}${keys.indexOf(String(key)) + 1}`;
  const announcements: Announcements = {
    onDragStart: ({ active }) => `Picked up block ${numberOf(active.id)}.`,
    onDragOver: ({ active, over }) =>
      over ? `Block ${numberOf(active.id)} is at place ${numberOf(over.id)}.` : '',
    onDragEnd: ({ active, over }) =>
      over ? `Block ${numberOf(active.id)} was dropped at place ${numberOf(over.id)}.` : '',
    onDragCancel: ({ active }) => `Block ${numberOf(active.id)} was put back.`,
  };

  const onDragEnd = ({ active, over }: DragEndEvent) => {
    if (over && active.id !== over.id) {
      onChange(arrayMove(blocks, keys.indexOf(String(active.id)), keys.indexOf(String(over.id))));
    }
  };

  return (
    <Stack gap={3}>
      <DndContext
        sensors={sensors}
        collisionDetection={closestCorners}
        modifiers={[alongTheList]}
        accessibility={{
          announcements,
          screenReaderInstructions: {
            draggable: 'Drag the block, or press the up or down arrow key to move it one place.',
          },
        }}
        onDragEnd={onDragEnd}>
        <SortableContext items={keys} strategy={verticalListSortingStrategy}>
          {blocks.map((block, i) => (
            <SortableBlock
              key={block.key}
              id={block.key}
              number={`${prefix}${i + 1}`}
              onMove={(delta) => onChange(move(blocks, i, delta))}
              onActive={(on) => onActive?.(on ? i : null)}>
              {(handle) => {
                const controls = (
                  <MoveAndDelete
                    index={i}
                    count={blocks.length}
                    onMove={(delta) => onChange(move(blocks, i, delta))}
                    onDelete={() => onChange(removeAt(blocks, i))}
                  />
                );
                return block.type === 'repeat' ? (
                  <GroupCard
                    group={block}
                    number={`${prefix}${i + 1}`}
                    active={active === i}
                    onChange={(group) => onChange(replaceAt(blocks, i, group as B))}
                    problems={problems}
                    cues={cues[block.key] ?? NO_CUES}
                    handle={handle}
                    controls={controls}
                  />
                ) : (
                  <StepCard
                    step={block}
                    number={`${prefix}${i + 1}`}
                    active={active === i}
                    onChange={(step) => onChange(replaceAt(blocks, i, step as B))}
                    problem={problems[block.key]}
                    cues={cues[block.key] ?? NO_CUES}
                    handle={handle}
                    controls={controls}
                  />
                );
              }}
            </SortableBlock>
          ))}
        </SortableContext>
      </DndContext>
      <HStack gap={2}>
        <AddStepMenu onAdd={(type) => add(newStep(type))} />
        {allowGroups && (
          <Button size="sm" variant="outline" onClick={() => add(newGroup())}>
            <LuRepeat /> Add repeat group
          </Button>
        )}
      </HStack>
    </Stack>
  );
};

/** Blocks are dragged up and down only. */
const alongTheList: Modifier = ({ transform }) => ({ ...transform, x: 0 });

/**
 * A block that can be dragged by its handle, which `children` places in the card. While
 * dragged it is lifted above the others. On the focused handle the up and down arrow keys move
 * it one place (dnd-kit's keyboard dragging skips places between blocks of different heights).
 */
const SortableBlock = ({
  id,
  number,
  onMove,
  onActive,
  children,
}: {
  id: string;
  number: string;
  onMove: (delta: number) => void;
  onActive: (active: boolean) => void;
  children: (handle: ReactNode) => ReactNode;
}) => {
  const {
    attributes,
    listeners,
    setNodeRef,
    setActivatorNodeRef,
    transform,
    transition,
    isDragging,
  } = useSortable({ id });
  const handle = (
    <IconButton
      ref={setActivatorNodeRef}
      size="xs"
      variant="ghost"
      color="fg.muted"
      cursor={isDragging ? 'grabbing' : 'grab'}
      touchAction="none"
      aria-label={`Drag block ${number}`}
      {...attributes}
      {...listeners}
      onKeyDown={(e) => {
        if (e.key === 'ArrowUp' || e.key === 'ArrowDown') {
          e.preventDefault();
          onMove(e.key === 'ArrowUp' ? -1 : 1);
        }
      }}>
      <LuGripVertical />
    </IconButton>
  );
  return (
    <Box
      ref={setNodeRef}
      id={`block-${id}`}
      style={{ transform: CSS.Translate.toString(transform), transition }}
      position="relative"
      zIndex={isDragging ? 'docked' : undefined}
      boxShadow={isDragging ? 'lg' : undefined}
      borderRadius="l3"
      onMouseEnter={() => onActive(true)}
      onMouseLeave={() => onActive(false)}
      onFocus={() => onActive(true)}
      tabIndex={-1}
      outline="none">
      {children(handle)}
    </Box>
  );
};

const AddStepMenu = ({ onAdd }: { onAdd: (type: WorkoutStepType) => void }) => (
  <Menu.Root onSelect={(e) => onAdd(e.value as WorkoutStepType)}>
    <Menu.Trigger asChild>
      <Button size="sm" variant="outline">
        <LuPlus /> Add block <LuChevronDown />
      </Button>
    </Menu.Trigger>
    <Portal>
      <Menu.Positioner>
        <Menu.Content>
          {STEP_TYPES.map(({ type, label }) => (
            <Menu.Item key={type} value={type}>
              {label}
            </Menu.Item>
          ))}
        </Menu.Content>
      </Menu.Positioner>
    </Portal>
  </Menu.Root>
);

/** The buttons that move a block one place up or down, and delete it */
const MoveAndDelete = ({
  index,
  count,
  onMove,
  onDelete,
}: {
  index: number;
  count: number;
  onMove: (delta: number) => void;
  onDelete: () => void;
}) => (
  <HStack gap={0}>
    <IconButton
      size="xs"
      variant="ghost"
      aria-label="Move up"
      disabled={index === 0}
      onClick={() => onMove(-1)}>
      <LuArrowUp />
    </IconButton>
    <IconButton
      size="xs"
      variant="ghost"
      aria-label="Move down"
      disabled={index === count - 1}
      onClick={() => onMove(1)}>
      <LuArrowDown />
    </IconButton>
    <IconButton
      size="xs"
      variant="ghost"
      colorPalette="red"
      aria-label="Delete block"
      onClick={onDelete}>
      <LuTrash2 />
    </IconButton>
  </HStack>
);

/** The left edge of a card, in the color of its zone; grey without a power target, as in the chart */
const accent = (step: DraftStep): string => {
  switch (step.type) {
    case 'steadyState':
      return zoneColor(step.power);
    case 'ramp':
      return zoneColor((step.powerLow + step.powerHigh) / 2);
    case 'interval':
      return zoneColor(step.onPower);
    case 'freeRide':
    case 'resistance':
      return 'gray.muted';
  }
};

const NO_CUES: DraftCue[] = [];

/** A block's cues, under it; those its new length no longer holds are marked */
const BlockCues = ({ cues, durationMs }: { cues: DraftCue[]; durationMs: number }) =>
  cues.length === 0 ? null : (
    <CueLines cues={cues.map((cue, i) => ({ ...cue, key: i }))} blockDurationMs={durationMs} />
  );

interface CardProps {
  number: string;
  active: boolean;
  /** Its cues, shown under it (they can't be changed here yet) */
  cues: DraftCue[];
  /** Drags the block to another place */
  handle: ReactNode;
  controls: ReactNode;
}

const StepCard = ({
  step,
  number,
  active,
  onChange,
  problem,
  cues,
  handle,
  controls,
}: CardProps & {
  step: DraftStep;
  onChange: (step: DraftStep) => void;
  problem?: string;
}) => (
  <Card.Root
    size="sm"
    variant="outline"
    borderStartWidth="4px"
    borderStartColor={accent(step)}
    borderColor={problem ? 'border.error' : active ? 'border.emphasized' : undefined}
    transition="border-color 0.15s">
    <Card.Body gap={3}>
      <Flex alignItems="center" columnGap={3} rowGap={2} wrap="wrap">
        {handle}
        <Text textStyle="sm" fontWeight="semibold" color="fg.muted" minWidth="6">
          {number}
        </Text>
        <NativeSelect.Root size="sm" width="36" flexShrink={0}>
          <NativeSelect.Field
            aria-label={`Type of block ${number}`}
            value={step.type}
            onChange={(e) => onChange(changeType(step, e.target.value as WorkoutStepType))}>
            {STEP_TYPES.map(({ type, label }) => (
              <option key={type} value={type}>
                {label}
              </option>
            ))}
          </NativeSelect.Field>
          <NativeSelect.Indicator />
        </NativeSelect.Root>
        {step.type === 'interval' && (
          <RepeatInput
            label={`Repeats of block ${number}`}
            value={step.repeat}
            onChange={(repeat) => onChange({ ...step, repeat })}
          />
        )}
        <Text textStyle="sm" color="fg.muted" flex={1}>
          {formatDuration(blockDuration(step))}
        </Text>
        {controls}
      </Flex>
      <StepFields step={step} onChange={onChange} />
      <BlockCues cues={cues} durationMs={blockDuration(step)} />
      {problem && (
        <Text textStyle="sm" color="fg.error">
          {problem}
        </Text>
      )}
    </Card.Body>
  </Card.Root>
);

/** The fields of a block's type. Each keeps its key across a change of type. */
const StepFields = ({
  step,
  onChange,
}: {
  step: DraftStep;
  onChange: (step: DraftStep) => void;
}) => {
  const power = (label: string, value: number, set: (power: number) => void) => (
    <PowerInput label={label} value={value} onChange={set} />
  );
  switch (step.type) {
    case 'steadyState':
      return (
        <Flex gap={3} wrap="wrap">
          <DurationInput
            label="Duration"
            value={step.duration}
            onChange={(duration) => onChange({ ...step, duration })}
          />
          {power('Power', step.power, (p) => onChange({ ...step, power: p }))}
          <CadenceInput
            label="Cadence"
            value={step.cadence}
            onChange={(cadence) => onChange({ ...step, cadence })}
          />
        </Flex>
      );
    case 'ramp':
      return (
        <Flex gap={3} wrap="wrap">
          <DurationInput
            label="Duration"
            value={step.duration}
            onChange={(duration) => onChange({ ...step, duration })}
          />
          {power('From', step.powerLow, (p) => onChange({ ...step, powerLow: p }))}
          {power('To', step.powerHigh, (p) => onChange({ ...step, powerHigh: p }))}
          <CadenceInput
            label="Cadence"
            value={step.cadence}
            onChange={(cadence) => onChange({ ...step, cadence })}
          />
        </Flex>
      );
    case 'interval':
      return (
        <Stack gap={3}>
          <Flex gap={3} wrap="wrap" alignItems="end">
            <Badge variant="surface" colorPalette="orange" marginBottom={2} minWidth="9">
              On
            </Badge>
            <DurationInput
              label="Duration"
              value={step.onDuration}
              onChange={(onDuration) => onChange({ ...step, onDuration })}
            />
            {power('Power', step.onPower, (p) => onChange({ ...step, onPower: p }))}
            <CadenceInput
              label="Cadence"
              value={step.onCadence}
              onChange={(onCadence) => onChange({ ...step, onCadence })}
            />
          </Flex>
          <Flex gap={3} wrap="wrap" alignItems="end">
            <Badge variant="surface" colorPalette="blue" marginBottom={2} minWidth="9">
              Off
            </Badge>
            <DurationInput
              label="Duration"
              value={step.offDuration}
              onChange={(offDuration) => onChange({ ...step, offDuration })}
            />
            {power('Power', step.offPower, (p) => onChange({ ...step, offPower: p }))}
            <CadenceInput
              label="Cadence"
              value={step.offCadence}
              onChange={(offCadence) => onChange({ ...step, offCadence })}
            />
          </Flex>
        </Stack>
      );
    case 'freeRide':
      return (
        <Flex gap={3} wrap="wrap" alignItems="end">
          <DurationInput
            label="Duration"
            value={step.duration}
            onChange={(duration) => onChange({ ...step, duration })}
          />
          <CadenceInput
            label="Cadence"
            value={step.cadence}
            onChange={(cadence) => onChange({ ...step, cadence })}
          />
          <Text textStyle="xs" color="fg.muted" paddingBottom={2}>
            No power target: ride as you like.
          </Text>
        </Flex>
      );
    case 'resistance':
      return (
        <Flex gap={3} wrap="wrap" alignItems="end">
          <DurationInput
            label="Duration"
            value={step.duration}
            onChange={(duration) => onChange({ ...step, duration })}
          />
          <ResistanceInput
            label="Resistance"
            value={step.percent}
            onChange={(percent) => onChange({ ...step, percent })}
          />
          <CadenceInput
            label="Cadence"
            value={step.cadence}
            onChange={(cadence) => onChange({ ...step, cadence })}
          />
          <Text textStyle="xs" color="fg.muted" paddingBottom={2}>
            ERG off: your legs and gears make the power. In % of what your trainer can do.
          </Text>
        </Flex>
      );
  }
};

const GroupCard = ({
  group,
  number,
  active,
  onChange,
  problems,
  cues,
  handle,
  controls,
}: CardProps & {
  group: DraftGroup;
  onChange: (group: DraftGroup) => void;
  problems: Record<string, string>;
}) => {
  const problem = problems[group.key];
  return (
    <Card.Root
      size="sm"
      variant="subtle"
      borderWidth="1px"
      borderColor={problem ? 'border.error' : active ? 'border.emphasized' : 'transparent'}
      transition="border-color 0.15s">
      <Card.Body gap={3}>
        <Flex alignItems="center" gap={3}>
          {handle}
          <Text textStyle="sm" fontWeight="semibold" color="fg.muted" minWidth="6">
            {number}
          </Text>
          <HStack gap={2}>
            <LuRepeat />
            <Text fontWeight="semibold">Repeat</Text>
          </HStack>
          <RepeatInput
            label={`Repeats of group ${number}`}
            value={group.repeat}
            onChange={(repeat) => onChange({ ...group, repeat })}
          />
          <Text textStyle="sm" color="fg.muted" flex={1}>
            {formatDuration(blockDuration(toBlocks([group])[0]))}
          </Text>
          {controls}
        </Flex>
        {problem && (
          <Text textStyle="sm" color="fg.error">
            {problem}
          </Text>
        )}
        <BlockCues cues={cues} durationMs={blockDuration(toBlocks([group])[0])} />
        <Box borderStartWidth="2px" paddingStart={3} marginStart={2}>
          <BlockListEditor
            blocks={group.blocks}
            onChange={(blocks) => onChange({ ...group, blocks })}
            problems={problems}
            prefix={`${number}.`}
          />
        </Box>
      </Card.Body>
    </Card.Root>
  );
};
