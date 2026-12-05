import { Button, HStack, Icon, Spinner, Text } from '@chakra-ui/react';
import { open } from '@tauri-apps/plugin-shell';
import { LuCircleCheck, LuCircleX, LuExternalLink, LuUpload } from 'react-icons/lu';
import { showError } from '@/errors';
import { CompletedWorkoutSummary } from '@/history/history.models';
import { activityUrl, uploadAction } from './intervals.models';
import { useIntervalsStatus, useUploadRide } from './useIntervals';

/**
 * Where a ride's upload to intervals.icu stands, with what the rider can do about it: open
 * the activity, upload it, or try again. Nothing for a ride that isn't going there while Fliets
 * isn't connected.
 */
export const RideUpload = ({ ride }: { ride: CompletedWorkoutSummary }) => {
  const { data: status } = useIntervalsStatus();
  const upload = useUploadRide();
  const connected = !!status?.account && !status.needsReconnect;
  const action = uploadAction(ride.upload, connected);

  if (ride.upload === null && action === null) {
    return null;
  }

  const requestUpload = () =>
    upload.mutate(ride.id, { onError: (e) => showError('Could not upload the ride', e) });

  return (
    <HStack gap={2} flexWrap="wrap" textStyle="sm">
      {ride.upload?.status === 'uploaded' && (
        <>
          <Icon as={LuCircleCheck} color="green.fg" />
          <Text>On intervals.icu</Text>
          {ride.upload.activityId && (
            <Button
              size="xs"
              variant="ghost"
              onClick={() =>
                ride.upload?.activityId && void open(activityUrl(ride.upload.activityId))
              }>
              Open
              <LuExternalLink />
            </Button>
          )}
        </>
      )}
      {ride.upload?.status === 'pending' && (
        <>
          <Spinner size="xs" />
          <Text color="fg.muted">
            {ride.upload.error
              ? `Waiting to upload to intervals.icu: ${ride.upload.error}`
              : 'Uploading to intervals.icu…'}
          </Text>
        </>
      )}
      {ride.upload?.status === 'failed' && (
        <>
          <Icon as={LuCircleX} color="fg.error" />
          <Text color="fg.error">
            {ride.upload.error ? `Upload failed: ${ride.upload.error}` : 'Upload failed'}
          </Text>
        </>
      )}
      {action && (
        <Button size="xs" variant="outline" loading={upload.isPending} onClick={requestUpload}>
          <LuUpload />
          {action === 'retry' ? 'Try again' : 'Upload to intervals.icu'}
        </Button>
      )}
    </HStack>
  );
};
