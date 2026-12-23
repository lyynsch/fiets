import { Box, Button, Flex, Grid, IconButton, Text } from '@chakra-ui/react';
import { ReactNode } from 'react';
import {
  LuLock,
  LuLockOpen,
  LuMinus,
  LuPlus,
  LuRepeat,
  LuSkipForward,
  LuTimer,
} from 'react-icons/lu';
import { formatDuration } from '@/calendar/calendar.models';
import { EXTEND_MS, MAX_PERCENT, MIN_PERCENT, OFFSET_STEP } from './ride.models';

interface RideControlsProps {
  /** The current interval's own offset */
  offset: {
    offset: number;
    unit: 'W' | '%';
    step: (steps: number) => void;
    canEase: boolean;
    canHarden: boolean;
  };
  /** ERG in the current interval; `toggle` is null when it has no power target */
  erg: { on: boolean; toggle: (() => void) | null };
  /** Holding the current interval until it is let go */
  hold: { held: boolean; toggle: (() => void) | null };
  /** Makes the current interval `EXTEND_MS` longer */
  onExtend: (() => void) | null;
  /** The current interval once more; `addsMs`: how much longer that makes the workout */
  repeat: { addsMs: number; onRepeat: (() => void) | null };
  /** null when there is no interval to go on with */
  onSkip: (() => void) | null;
  intensity: { percent: number; step: (steps: number) => void; reset: () => void };
}

/**
 * What the rider changes while riding, in a low bar that stays at the bottom of the window, its
 * buttons solid and wide, to hit from the bike: only this interval, by 5 W (or 5 % of
 * resistance) per tap, and the whole workout, by 1 % of every target per tap; below them this
 * interval with ERG off, held, longer, once more or skipped. The keys (`useRideKeys`) do the
 * same.
 * A click doesn't focus a button, or the next Space would press it again instead of pausing;
 * Tab still does. From `md` on both steppers are in one row, so the screen fits a low window;
 * the labels go above the values where there is no room beside them.
 */
export const RideControls = ({
  offset,
  erg,
  hold,
  onExtend,
  repeat,
  onSkip,
  intensity,
}: RideControlsProps) => (
  <Grid
    onMouseDown={(event) => event.preventDefault()}
    position="sticky"
    bottom={0}
    zIndex={1}
    templateColumns={{ base: '1fr', md: '1fr 1fr' }}
    columnGap={{ base: 4, lg: 8 }}
    rowGap={LOW_WINDOW_GAP}
    paddingX={{ base: 2, sm: 3, lg: 5 }}
    paddingY={LOW_WINDOW_GAP}
    borderWidth="1px"
    borderRadius="l3"
    bg="bg.panel">
    <Stepper
      label="This interval"
      value={offset.offset > 0 ? `+${offset.offset}` : `${offset.offset}`}
      unit={offset.unit}
      easier={{
        label: `This interval easier by ${OFFSET_STEP} ${offset.unit}`,
        onClick: offset.canEase ? () => offset.step(-1) : null,
      }}
      harder={{
        label: `This interval harder by ${OFFSET_STEP} ${offset.unit}`,
        onClick: offset.canHarden ? () => offset.step(1) : null,
      }}
    />
    <Stepper
      label="Intensity"
      value={`${intensity.percent}`}
      unit="%"
      easier={{
        label: 'Easier by 1 %',
        onClick: intensity.percent > MIN_PERCENT ? () => intensity.step(-1) : null,
      }}
      harder={{
        label: 'Harder by 1 %',
        onClick: intensity.percent < MAX_PERCENT ? () => intensity.step(1) : null,
      }}
      action={
        <Button
          size="sm"
          variant="ghost"
          onClick={intensity.reset}
          aria-label="Reset to 100 %"
          visibility={intensity.percent === 100 ? 'hidden' : undefined}>
          Reset
        </Button>
      }
    />
    <Grid
      role="group"
      aria-label="This interval's time and ERG"
      gridColumn="1 / -1"
      templateColumns="repeat(5, 1fr)"
      gap={{ base: 1, sm: 2 }}>
      <Action
        label="ERG in this interval"
        text={erg.on ? 'ERG on' : 'ERG off'}
        pressed={erg.on}
        onClick={erg.toggle}
      />
      <Action
        label="Hold this interval"
        text={hold.held ? 'Held' : 'Hold'}
        icon={hold.held ? <LuLock /> : <LuLockOpen />}
        pressed={hold.held}
        standsOut={hold.held}
        onClick={hold.toggle}
      />
      <Action
        label={`This interval ${EXTEND_MS / 1000} s longer`}
        text={`+${EXTEND_MS / 1000} s`}
        icon={<LuTimer />}
        onClick={onExtend}
      />
      <Action
        label={`Repeat this interval, ${formatDuration(repeat.addsMs)} more`}
        text="Repeat"
        detail={`+${formatDuration(repeat.addsMs)}`}
        icon={<LuRepeat />}
        onClick={repeat.onRepeat}
      />
      <Action label="Skip this interval" text="Skip" icon={<LuSkipForward />} onClick={onSkip} />
    </Grid>
  </Grid>
);

/** A button for the current interval, its icon only where there is room; `pressed` for a toggle */
const Action = ({
  label,
  text,
  detail,
  icon,
  pressed,
  standsOut = false,
  onClick,
}: {
  label: string;
  text: string;
  detail?: string;
  icon?: ReactNode;
  pressed?: boolean;
  /** For a state the rider has to end themselves */
  standsOut?: boolean;
  /** null: disabled */
  onClick: (() => void) | null;
}) => (
  <Button
    size={{ base: 'md', lg: 'lg' }}
    height={{ md: 'clamp(2.25rem, 6vh, 2.75rem)' }}
    minWidth={0}
    paddingX={{ base: 1, sm: 2 }}
    variant={standsOut ? 'solid' : pressed ? 'subtle' : 'outline'}
    colorPalette={standsOut ? 'blue' : undefined}
    onClick={() => onClick?.()}
    disabled={!onClick}
    aria-label={label}
    aria-pressed={pressed}>
    <Box display={{ base: 'none', sm: 'contents' }}>{icon}</Box>
    {text}
    {detail && (
      <Box as="span" display={{ base: 'none', lg: 'inline' }} color="fg.muted">
        {detail}
      </Box>
    )}
  </Button>
);

interface StepButton {
  label: string;
  /** null: disabled */
  onClick: (() => void) | null;
}

/** A value with a button to either side, its label before it and maybe an action after it */
const Stepper = ({
  label,
  value,
  unit,
  easier,
  harder,
  action,
}: {
  label: string;
  value: string;
  unit: string;
  easier: StepButton;
  harder: StepButton;
  action?: ReactNode;
}) => (
  <Grid
    role="group"
    aria-label={label}
    templateColumns={{ base: '1fr auto', sm: '1fr auto 1fr', md: '1fr auto', lg: '1fr auto 1fr' }}
    alignItems="center"
    gap={{ base: 2, sm: 3, md: 2, lg: 3 }}>
    <Text
      display={{ base: 'none', sm: 'block', md: 'none', lg: 'block' }}
      textStyle="sm"
      {...LABEL}>
      {label}
    </Text>
    <Flex alignItems="center" gap={{ base: 1, sm: 4, md: 1, lg: 2, xl: 4 }}>
      <Step {...easier} icon={<LuMinus />} />
      <Box minWidth={{ base: 20, sm: 24, md: 20, lg: 24 }} textAlign="center">
        <Text
          display={{ base: 'block', sm: 'none', md: 'block', lg: 'none' }}
          textStyle="2xs"
          {...LABEL}>
          {label}
        </Text>
        <Text
          fontSize={{ base: '3xl', lg: '4xl' }}
          fontWeight="semibold"
          lineHeight="1"
          fontVariantNumeric="tabular-nums"
          whiteSpace="nowrap">
          {value}
          <Box as="span" fontSize="xl" color="fg.muted" marginStart={1}>
            {unit}
          </Box>
        </Text>
      </Box>
      <Step {...harder} icon={<LuPlus />} />
    </Flex>
    {action && <Box justifySelf="end">{action}</Box>}
  </Grid>
);

/** Smaller on a low window, as the rest of the ride screen is */
const LOW_WINDOW_GAP = { base: 2, md: 'clamp(0.25rem, 1vh, 0.5rem)' };

const LABEL = {
  fontWeight: 'semibold',
  letterSpacing: 'wider',
  textTransform: 'uppercase',
  color: 'fg.muted',
} as const;

const Step = ({ label, onClick, icon }: StepButton & { icon: ReactNode }) => (
  <IconButton
    aria-label={label}
    size="xl"
    height={{ md: 'clamp(2.5rem, 7vh, 3rem)' }}
    minWidth={{ base: 12, sm: 24, md: 12, lg: 14, xl: 20 }}
    onClick={() => onClick?.()}
    disabled={!onClick}>
    {icon}
  </IconButton>
);
