import { Button, CloseButton, Dialog, Portal, Text } from '@chakra-ui/react';
import { ReactElement, ReactNode, useState } from 'react';

interface ConfirmDeleteProps {
  /** The question, e.g. "Delete this ride?" */
  title: string;
  /** What deleting does and what stays */
  description: ReactNode;
  onConfirm: () => void;
  /** The button that deletes, "Delete" unless the deleting has a better name */
  confirmLabel?: string;
  /** The button that asks */
  children: ReactElement;
}

/** Asks before deleting: `children` opens the question, and only Delete there deletes. */
export const ConfirmDelete = ({
  title,
  description,
  onConfirm,
  confirmLabel = 'Delete',
  children,
}: ConfirmDeleteProps) => {
  const [open, setOpen] = useState(false);

  const confirm = () => {
    setOpen(false);
    onConfirm();
  };

  return (
    <Dialog.Root role="alertdialog" size="sm" open={open} onOpenChange={(e) => setOpen(e.open)}>
      <Dialog.Trigger asChild>{children}</Dialog.Trigger>
      <Portal>
        <Dialog.Backdrop />
        <Dialog.Positioner>
          <Dialog.Content>
            <Dialog.Header>
              <Dialog.Title>{title}</Dialog.Title>
            </Dialog.Header>
            <Dialog.Body>
              <Text>{description}</Text>
            </Dialog.Body>
            <Dialog.Footer>
              <Dialog.ActionTrigger asChild>
                <Button variant="outline">Cancel</Button>
              </Dialog.ActionTrigger>
              <Button colorPalette="red" onClick={confirm}>
                {confirmLabel}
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
