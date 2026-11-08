import {
  Badge,
  Button,
  Card,
  Field,
  Flex,
  HStack,
  Icon,
  IconButton,
  NumberInput,
  Stack,
  Text,
} from '@chakra-ui/react';
import { invoke } from '@tauri-apps/api/core';
import { useMemo, useState } from 'react';
import { LuCircleCheck, LuCircleDashed, LuPencil, LuPlay } from 'react-icons/lu';
import { Link as RouterLink, useNavigate } from 'react-router-dom';
import { formatDuration } from '@/calendar/calendar.models';
import { BluetoothDevice } from '@/device/device.models';
import { useDevicesInUse } from '@/device/useDevices';
import { showError } from '@/errors';
import { useUserProfile } from '@/profile';
import { WorkoutChart } from './WorkoutChart';
import { asWorkoutBlock, totalDuration } from './workoutBlocks.models';
import { SelectedWorkout } from './workoutLibrary.models';

/** The FTP a ride starts with when the profile has none */
const DEFAULT_FTP = 100;
const MIN_FTP = 10;
const MAX_FTP = 800;

/**
 * The selected workout, ready to ride: its profile at the rider's FTP (from the profile,
 * changeable for this ride), the devices, and Start, which needs a connected trainer. Change
 * goes to the library to pick another.
 */
export const ReadyCard = ({ workout }: { workout: SelectedWorkout }) => {
  const navigate = useNavigate();
  const profileFtp = useUserProfile().data?.ftp ?? null;
  const [ftpForThisRide, setFtpForThisRide] = useState<number | null>(null);
  const [editingFtp, setEditingFtp] = useState(false);
  const ftp = ftpForThisRide ?? profileFtp ?? DEFAULT_FTP;
  const ftpIsValid = Number.isInteger(ftp) && ftp >= MIN_FTP && ftp <= MAX_FTP;
  const { trainer, heartRateMonitor } = useDevicesInUse();
  const trainerReady = trainer?.isConnected ?? false;
  const [starting, setStarting] = useState(false);

  const blocks = useMemo(() => workout.blocks.map(asWorkoutBlock), [workout]);

  const start = () => {
    setStarting(true);
    invoke('start_workout', { baseFtp: ftp })
      .catch((e) => showError('Failed to start the workout', e))
      .finally(() => setStarting(false));
  };

  return (
    <Card.Root>
      <Card.Header>
        <Flex justifyContent="space-between" alignItems="start" gap={4} wrap="wrap">
          <Stack gap={1}>
            <Card.Title textStyle="2xl">{workout.name}</Card.Title>
            <HStack gap={2}>
              <Text color="fg.muted">{formatDuration(totalDuration(blocks))}</Text>
              {workout.plannedWorkoutId !== null && <Badge colorPalette="blue">Planned</Badge>}
            </HStack>
          </Stack>
          <Button variant="outline" size="sm" onClick={() => navigate('/library')}>
            Change
          </Button>
        </Flex>
      </Card.Header>
      <Card.Body gap={6}>
        {blocks.length > 0 ? (
          <WorkoutChart blocks={blocks} ftp={ftpIsValid ? ftp : DEFAULT_FTP} height="48" />
        ) : (
          <Text color="fg.muted">This workout has no blocks.</Text>
        )}
        <Flex gap={8} wrap="wrap" alignItems="start">
          <FtpSetting
            ftp={ftp}
            editing={editingFtp}
            fromProfile={ftpForThisRide === null && profileFtp !== null}
            onEdit={() => setEditingFtp(true)}
            onChange={setFtpForThisRide}
            invalid={!ftpIsValid}
          />
          <Stack gap={1}>
            <Text textStyle="sm" color="fg.muted">
              Devices
            </Text>
            <DeviceLine label="Trainer" device={trainer} />
            <DeviceLine label="Heart rate monitor" device={heartRateMonitor} optional />
          </Stack>
        </Flex>
      </Card.Body>
      <Card.Footer justifyContent="flex-end" gap={3}>
        {!trainerReady && (
          <Text textStyle="sm" color="fg.muted">
            Connect a trainer to start.
          </Text>
        )}
        <Button
          size="lg"
          onClick={start}
          loading={starting}
          disabled={!trainerReady || !ftpIsValid || blocks.length === 0}>
          <LuPlay /> Start
        </Button>
      </Card.Footer>
    </Card.Root>
  );
};

const FtpSetting = ({
  ftp,
  editing,
  fromProfile,
  onEdit,
  onChange,
  invalid,
}: {
  ftp: number;
  editing: boolean;
  fromProfile: boolean;
  onEdit: () => void;
  onChange: (ftp: number) => void;
  invalid: boolean;
}) =>
  editing ? (
    <Field.Root invalid={invalid} width="40">
      <Field.Label>FTP for this ride</Field.Label>
      <NumberInput.Root
        defaultValue={`${ftp}`}
        min={MIN_FTP}
        max={MAX_FTP}
        onValueChange={(e) => onChange(e.valueAsNumber)}>
        <NumberInput.Control />
        <NumberInput.Input autoFocus />
      </NumberInput.Root>
      <Field.ErrorText>
        Between {MIN_FTP} and {MAX_FTP} W
      </Field.ErrorText>
    </Field.Root>
  ) : (
    <Stack gap={1}>
      <Text textStyle="sm" color="fg.muted">
        FTP {fromProfile ? 'from your profile' : ''}
      </Text>
      <HStack gap={1}>
        <Text textStyle="xl" fontWeight="semibold">
          {ftp} W
        </Text>
        <IconButton
          aria-label="Change the FTP for this ride"
          variant="ghost"
          size="xs"
          onClick={onEdit}>
          <LuPencil />
        </IconButton>
      </HStack>
    </Stack>
  );

const DeviceLine = ({
  label,
  device,
  optional = false,
}: {
  label: string;
  device: BluetoothDevice | null;
  optional?: boolean;
}) => {
  const connected = device?.isConnected ?? false;
  return (
    <HStack gap={2}>
      <Icon
        as={connected ? LuCircleCheck : LuCircleDashed}
        color={connected ? 'green.fg' : 'fg.muted'}
      />
      <Text>
        {label}:{' '}
        {connected
          ? device?.name
          : device
            ? 'reconnecting…'
            : optional
              ? 'none (optional)'
              : 'not connected'}
      </Text>
      {!connected && (
        <Button asChild variant="plain" size="xs" colorPalette="blue" paddingX={0}>
          <RouterLink to="/device">Connect</RouterLink>
        </Button>
      )}
    </HStack>
  );
};
