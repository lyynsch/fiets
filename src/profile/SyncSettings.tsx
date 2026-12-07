import { Stack } from '@chakra-ui/react';
import { IntervalsConnection } from '@/intervals/IntervalsConnection';
import { SyncConnection } from '@/sync/SyncConnection';
import { Section } from './Section';

/** The profile's sync tab: intervals.icu and the rider's other devices. */
export const SyncSettings = () => (
  <Stack gap={6}>
    <Section title="intervals.icu">
      <IntervalsConnection />
    </Section>
    <Section title="Sync between devices">
      <SyncConnection />
    </Section>
  </Stack>
);
