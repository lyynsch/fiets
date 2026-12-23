import { Box, Center, Heading, Stack, Table, Text } from '@chakra-ui/react';
import { useMemo } from 'react';
import { formatWorkoutTime } from '@/workout/liveRecording.models';
import { RecordingChart } from '@/workout/RecordingChart';
import { CompletedWorkoutDetail } from './history.models';
import { rideLog } from './rideLog.models';

/**
 * A ride's chart and below it what happened beside the plan: the intervals the rider changed, the
 * intensity and the pauses, each numbered as its marker on the chart.
 */
export const RideRecording = ({ ride }: { ride: CompletedWorkoutDetail }) => {
  const log = useMemo(() => rideLog(ride), [ride]);
  const markers = useMemo(
    () => log.map(({ workoutMs, title, detail }) => ({ workoutMs, label: `${title}: ${detail}` })),
    [log]
  );

  return (
    <Stack gap={6}>
      <RecordingChart series={ride.series} markers={markers} />
      {log.length > 0 && (
        <Box>
          <Heading size="sm" marginBottom={2}>
            What happened
          </Heading>
          <Table.Root size="sm" aria-label="What happened during the ride">
            <Table.Body>
              {log.map(({ workoutMs, title, detail }, i) => (
                <Table.Row key={i} bg="transparent">
                  <Table.Cell width="1px" paddingStart={0} verticalAlign="top">
                    <NumberBadge value={i + 1} />
                  </Table.Cell>
                  <Table.Cell
                    width="1px"
                    verticalAlign="top"
                    color="fg.muted"
                    textAlign="end"
                    fontVariantNumeric="tabular-nums">
                    {formatWorkoutTime(workoutMs)}
                  </Table.Cell>
                  <Table.Cell paddingEnd={0}>
                    <Text as="span" fontWeight="medium">
                      {title}
                    </Text>
                    <Text as="span" color="fg.muted" marginStart={2}>
                      {detail}
                    </Text>
                  </Table.Cell>
                </Table.Row>
              ))}
            </Table.Body>
          </Table.Root>
        </Box>
      )}
    </Stack>
  );
};

/** As the chart's markers look */
const NumberBadge = ({ value }: { value: number }) => (
  <Center
    minWidth="5"
    height="5"
    paddingX={1}
    borderRadius="full"
    bg="fg"
    color="bg"
    fontSize="11px"
    fontWeight="semibold"
    lineHeight="1">
    {value}
  </Center>
);
