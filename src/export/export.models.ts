/** `ExportFormatDto` in src-tauri/src/ipc/export.rs */
export type ExportFormat = 'csv' | 'json' | 'xml';

export const EXPORT_FORMATS: { value: ExportFormat; label: string; description: string }[] = [
  { value: 'csv', label: 'CSV', description: 'Tables for a spreadsheet' },
  { value: 'json', label: 'JSON', description: 'For scripts and other programs' },
  { value: 'xml', label: 'XML', description: 'The same as JSON, for programs that read XML' },
];

/** `ExportSummaryDto` in src-tauri/src/ipc/export.rs: what an export wrote */
export interface ExportSummary {
  /** Those of plans and rides that aren't in the library included */
  workouts: number;
  plans: number;
  rides: number;
  /** Workouts and recordings this Fiets can't read, left out */
  unreadable: number;
}

/** The name the save dialog suggests, by the rider's local day */
export const exportFileName = (now: Date): string => {
  const pad = (value: number) => String(value).padStart(2, '0');
  return `fiets-export-${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}.zip`;
};

const count = (n: number, noun: string) => `${n} ${noun}${n === 1 ? '' : 's'}`;

/** What the rider is told once the export is written; a warning if something was left out. */
export const exportNotice = ({
  workouts,
  plans,
  rides,
  unreadable,
}: ExportSummary): { type: 'success' | 'warning'; title: string; description: string } => {
  const written = `${count(workouts, 'workout')}, ${count(plans, 'plan')} and ${count(rides, 'ride')}.`;
  return unreadable === 0
    ? { type: 'success', title: 'Your data was exported', description: written }
    : {
        type: 'warning',
        title: 'Your data was exported, but not all of it',
        description: `${written} ${unreadable} of the workouts and recordings couldn't be read, most likely saved by a newer version of Fiets.`,
      };
};
