import { Flex, Stat } from '@chakra-ui/react';
import { listen } from '@tauri-apps/api/event';
import { useEffect, useState } from 'react';
import { RideData } from './rideData.models';

/**
 * The trainer's latest Indoor Bike Data, about once a second while a trainer is connected
 * (`indoor_bike_data`, RIDE_DATA in src-tauri/src/app/events.rs).
 */
export const RideDataDisplay = () => {
  const [rideData, setRideData] = useState<RideData | null>(null);

  useEffect(() => {
    const unlisten = listen<RideData>('indoor_bike_data', (e) => setRideData(e.payload));
    return () => {
      unlisten.then((f) => f());
    };
  }, []);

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
          {rideData ? Math.round(rideData.cadence) : '–'} <Stat.ValueUnit>rpm</Stat.ValueUnit>
        </Stat.ValueText>
      </Stat.Root>
      <Stat.Root>
        <Stat.Label>Speed</Stat.Label>
        <Stat.ValueText>
          {rideData ? rideData.speed.toFixed(1) : '–'} <Stat.ValueUnit>km/h</Stat.ValueUnit>
        </Stat.ValueText>
      </Stat.Root>
    </Flex>
  );
};
