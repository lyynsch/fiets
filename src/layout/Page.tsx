import { Heading, Stack } from '@chakra-ui/react';
import { ReactNode } from 'react';

interface PageProps {
  title: string;
  children: ReactNode;
}

/** A page's title and content, spaced the same on every page. */
export const Page = ({ title, children }: PageProps) => (
  <Stack gap={8}>
    <Heading as="h1" size="2xl">
      {title}
    </Heading>
    {children}
  </Stack>
);
