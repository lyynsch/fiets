import { Flex, Heading, Stack } from '@chakra-ui/react';
import { ReactNode } from 'react';

interface PageProps {
  title: string;
  /** Shown at the title's end, e.g. the page's main buttons */
  actions?: ReactNode;
  children: ReactNode;
}

/** A page's title and content, spaced the same on every page. */
export const Page = ({ title, actions, children }: PageProps) => (
  <Stack gap={8}>
    <Flex alignItems="center" justifyContent="space-between" gap={4} wrap="wrap">
      <Heading as="h1" size="2xl">
        {title}
      </Heading>
      {actions}
    </Flex>
    {children}
  </Stack>
);
