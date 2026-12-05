import { useQueryClient } from '@tanstack/react-query';
import { invoke } from '@tauri-apps/api/core';
import { useEffect } from 'react';
import { useNavigate } from 'react-router-dom';
import { toaster } from '@/components/ui/toaster';
import { errorMessage } from '@/errors';
import { recoveredRidesNotice } from './history.models';
import { HISTORY_KEY } from './useHistory';

/**
 * Tells the rider once, at startup, about the rides recovered from the last run
 * (`take_recovered_rides`, which waits for the recovery), with a way to the calendar. Reloads
 * the history, which may have been read before they were back.
 */
export const useRecoveredRidesNotice = () => {
  const queryClient = useQueryClient();
  const navigate = useNavigate();
  useEffect(() => {
    // Not cancelled on unmount: the backend tells the number once, so a second call (React's
    // strict mode mounts twice) gets 0 and the first must still show it.
    invoke<number>('take_recovered_rides')
      .then((count) => {
        const notice = recoveredRidesNotice(count);
        if (!notice) {
          return;
        }
        void queryClient.invalidateQueries({ queryKey: HISTORY_KEY });
        toaster.create({
          // One toast, also if it were told twice.
          id: 'recovered-rides',
          type: 'info',
          ...notice,
          duration: 15_000,
          closable: true,
          action: { label: 'Open calendar', onClick: () => navigate('/calendar') },
        });
      })
      .catch((e) => console.error(`Could not ask for the recovered rides. ${errorMessage(e)}`));
  }, [queryClient, navigate]);
};
