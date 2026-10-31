import { Box, Container, Flex } from '@chakra-ui/react';
import { Outlet } from 'react-router-dom';
import { Sidebar } from './Sidebar';

/**
 * The layout every page is shown in: the sidebar, and beside it the page, which scrolls on its
 * own. The page's margins are Chakra's `Container` gutters (4, 6 and 8 from `base` to `lg`),
 * with the same space above and below, so every page lines up the same way.
 */
export const AppShell = () => (
  <Flex height="100vh" overflow="hidden">
    <Sidebar />
    <Box as="main" flex={1} minWidth={0} overflowY="auto">
      <Container paddingY={{ base: 4, md: 6, lg: 8 }}>
        <Outlet />
      </Container>
    </Box>
  </Flex>
);
