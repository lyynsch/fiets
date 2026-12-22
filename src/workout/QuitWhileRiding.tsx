import { Button, CloseButton, Dialog, Portal, Text } from '@chakra-ui/react';
import { invoke } from '@tauri-apps/api/core';
import { useState } from 'react';
import { showError } from '@/errors';
import { useTauriEvent } from '@/useTauriEvent';

/**
 * Asks before quitting while riding: the backend holds the window open and sends
 * `quit_requested` (QUIT_REQUESTED in src-tauri/src/app/events.rs) and waits for
 * `quit_request_shown`. Quit stops the workout and saves the ride as far as it went.
 */
export const QuitWhileRiding = () => {
  const [open, setOpen] = useState(false);
  useTauriEvent<null>('quit_requested', () => {
    setOpen(true);
    // Without this, the backend takes the next close for one with nothing to ask and quits.
    invoke('quit_request_shown').catch((e) => showError('Failed to ask before quitting', e));
  });

  const quit = () => {
    setOpen(false);
    invoke('quit_app').catch((e) => showError('Failed to quit', e));
  };

  return (
    <Dialog.Root role="alertdialog" size="sm" open={open} onOpenChange={(e) => setOpen(e.open)}>
      <Portal>
        <Dialog.Backdrop />
        <Dialog.Positioner>
          <Dialog.Content>
            <Dialog.Header>
              <Dialog.Title>Quit during the workout?</Dialog.Title>
            </Dialog.Header>
            <Dialog.Body>
              <Text>The workout stops, and the ride is saved as far as you got.</Text>
            </Dialog.Body>
            <Dialog.Footer>
              <Dialog.ActionTrigger asChild>
                <Button variant="outline">Keep riding</Button>
              </Dialog.ActionTrigger>
              <Button colorPalette="red" onClick={quit}>
                Stop and quit
              </Button>
            </Dialog.Footer>
            <Dialog.CloseTrigger asChild>
              <CloseButton size="sm" />
            </Dialog.CloseTrigger>
          </Dialog.Content>
        </Dialog.Positioner>
      </Portal>
    </Dialog.Root>
  );
};
