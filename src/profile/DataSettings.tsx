import { DataExport } from '@/export';
import { Section } from './Section';

/** The profile's data tab: taking everything out of Fiets. */
export const DataSettings = () => (
  <Section title="Export your data">
    <DataExport />
  </Section>
);
