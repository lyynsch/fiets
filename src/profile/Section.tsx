import { Card, Heading, Stack, StackSeparator } from '@chakra-ui/react';
import { ReactNode } from 'react';

/** A titled card of the profile's, its rows separated by lines. */
export const Section = ({ title, children }: { title: string; children: ReactNode }) => (
  <Stack gap={2}>
    <Heading as="h2" size="sm">
      {title}
    </Heading>
    <Card.Root size="sm">
      <Stack separator={<StackSeparator />} gap={0}>
        {children}
      </Stack>
    </Card.Root>
  </Stack>
);
