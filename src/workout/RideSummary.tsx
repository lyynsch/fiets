import { Button, HStack, Spinner, Stack, Text } from '@chakra-ui/react';
import { useNavigate } from 'react-router-dom';
import { DELETED_WORKOUT } from '@/calendar/calendar.models';
import { errorMessage } from '@/errors';
import { END_LABELS } from '@/history/history.models';
import { PerceivedEffortPicker } from '@/history/PerceivedEffortPicker';
import { RideStatsGrid } from '@/history/RideStats';
import { useCompletedWorkoutOfRecording } from '@/history/useHistory';
import { RideUpload } from '@/intervals/RideUpload';
import { Page } from '@/layout';
import { formatDateTime, useDateFormat } from '@/profile';
import { RecordingChart } from './RecordingChart';

/**
 * The ride just ended: how hard it felt, asked of the rider, and its stats and chart, as the
 * calendar shows a ride, once its record is saved. Done goes back to the workout, ready to ride
 * again.
 */
export const RideSummary = ({
  recordingId,
  onDone,
}: {
  recordingId: string;
  onDone: () => void;
}) => {
  const navigate = useNavigate();
  const dateFormat = useDateFormat();
  const { data: ride, error } = useCompletedWorkoutOfRecording(recordingId);

  return (
    <Page
      title={ride ? ride.workoutName ?? DELETED_WORKOUT : 'Ride done'}
      actions={
        <HStack gap={2}>
          <Button variant="outline" onClick={() => navigate('/calendar')}>
            Open the calendar
          </Button>
          <Button onClick={onDone}>Done</Button>
        </HStack>
      }>
      {error && <Text color="fg.error">The ride could not be loaded. {errorMessage(error)}</Text>}
      {!ride && !error && (
        <HStack gap={3} color="fg.muted">
          <Spinner size="sm" />
          <Text>Saving the ride…</Text>
        </HStack>
      )}
      {ride && (
        <Stack gap={8}>
          <Stack gap={2}>
            <Text color="fg.muted">
              {END_LABELS[ride.end]} · {formatDateTime(new Date(ride.startedAt), dateFormat)}
            </Text>
            <RideUpload ride={ride} />
          </Stack>
          <PerceivedEffortPicker ride={ride} />
          <RideStatsGrid ride={ride} />
          <RecordingChart series={ride.series} />
        </Stack>
      )}
    </Page>
  );
};
