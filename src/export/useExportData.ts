import { useMutation } from '@tanstack/react-query';
import { invoke } from '@tauri-apps/api/core';
import { save } from '@tauri-apps/plugin-dialog';
import { toaster } from '@/components/ui/toaster';
import { showError } from '@/errors';
import { ExportFormat, ExportSummary, exportFileName, exportNotice } from './export.models';

/**
 * Asks where to save the export and writes it there (`export_data`); null if the rider
 * cancelled. A toast says how it went, also when the rider has left the page by then.
 */
export const useExportData = () =>
  useMutation({
    mutationFn: async (format: ExportFormat): Promise<ExportSummary | null> => {
      const file = await save({
        title: 'Export your data',
        defaultPath: exportFileName(new Date()),
        filters: [{ name: 'Zip archive', extensions: ['zip'] }],
      });
      return file === null ? null : invoke<ExportSummary>('export_data', { file, format });
    },
    onSuccess: (summary) => {
      if (summary !== null) {
        toaster.create(exportNotice(summary));
      }
    },
    onError: (e) => showError('Your data was not exported', e),
  });
