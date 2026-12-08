import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { useEffect } from 'react';
import { Toaster, toaster } from '@/components/ui/toaster';
import { useFollowDevices } from '@/device';
import { AppError, errorMessage } from '@/errors';
import { useRecoveredRidesNotice } from '@/history';
import { useFollowIntervals } from '@/intervals';
import { useFollowSync } from '@/sync';
import { AppShell } from '@/layout';
import { QuitWhileRiding } from '@/workout';

const showBackgroundError = (error: AppError) => {
  console.error(`Background error (${error.kind}): ${error.message}`);
  toaster.create({
    type: 'error',
    title: 'Something went wrong',
    description: error.message,
  });
};

const App = () => {
  // DEVICES_UPDATED only sends changes, so the list is kept while the device page is closed.
  useFollowDevices();
  // INTERVALS_STATUS says when a sync changed the plans or the rides, whatever page is open.
  useFollowIntervals();
  useFollowSync();
  // The rides an earlier run was still recording or saving when it closed.
  useRecoveredRidesNotice();

  // Errors from background tasks (APP_ERROR in src-tauri/src/app/events.rs) have no invoke to
  // reject, so they are shown here, whatever page is open. The backend holds those reported
  // before anyone listened; they are taken once listening, so none falls in between.
  useEffect(() => {
    const unlisten = listen<AppError>('app_error', (e) => showBackgroundError(e.payload));
    unlisten
      .then(() => invoke<AppError[]>('take_pending_app_errors'))
      .then((errors) => errors.forEach(showBackgroundError))
      .catch((e) => console.error(`Could not take the pending errors. ${errorMessage(e)}`));
    return () => {
      unlisten.then((f) => f());
    };
  }, []);

  return (
    <>
      <AppShell />
      <QuitWhileRiding />
      <Toaster />
    </>
  );
};

export default App;
