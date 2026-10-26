import { Flex, Stat } from '@chakra-ui/react';
import { useLatestEvent } from '@/useTauriEvent';
import { HeartRateData, RideData } from './rideData.models';

/**
 * The trainer's latest Indoor Bike Data, about once a second while a trainer is connected
 * (`indoor_bike_data`, RIDE_DATA in src-tauri/src/app/events.rs), and the heart rate monitor's
 * latest heart rate while one is connected (`heart_rate`, HEART_RATE).
 */
export const RideDataDisplay = () => {
  const rideData = useLatestEvent<RideData>('indoor_bike_data');
  const heartRate = useLatestEvent<HeartRateData>('heart_rate');

  return (
    <Flex columnGap={8}>
      <Stat.Root>
        <Stat.Label>Power</Stat.Label>
        <Stat.ValueText>
          {rideData?.power ?? '–'} <Stat.ValueUnit>W</Stat.ValueUnit>
        </Stat.ValueText>
      </Stat.Root>
      <Stat.Root>
        <Stat.Label>Cadence</Stat.Label>
        <Stat.ValueText>
          {rideData?.cadence != null ? Math.round(rideData.cadence) : '–'}{' '}
          <Stat.ValueUnit>rpm</Stat.ValueUnit>
        </Stat.ValueText>
      </Stat.Root>
      <Stat.Root>
        <Stat.Label>Heart rate</Stat.Label>
        <Stat.ValueText>
          {heartRate?.heartRate ?? '–'} <Stat.ValueUnit>bpm</Stat.ValueUnit>
        </Stat.ValueText>
      </Stat.Root>
      <Stat.Root>
        <Stat.Label>Speed</Stat.Label>
        <Stat.ValueText>
          {rideData?.speed != null ? rideData.speed.toFixed(1) : '–'}{' '}
          <Stat.ValueUnit>km/h</Stat.ValueUnit>
        </Stat.ValueText>
      </Stat.Root>
    </Flex>
  );
};
