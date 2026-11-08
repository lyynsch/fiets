import { Box, Container, Flex } from '@chakra-ui/react';
import { Navigate, Outlet, useMatch } from 'react-router-dom';
import { useWorkoutProgress } from '@/workout/useWorkoutProgress';
import { isRiding } from '@/workout/workoutProgress.models';
import { Sidebar } from './Sidebar';

/**
 * The layout every page is shown in: the sidebar, and beside it the page, which scrolls on its
 * own. The page's margins are Chakra's `Container` gutters (4, 6 and 8 from `base` to `lg`),
 * with the same space above and below, so every page lines up the same way.
 *
 * While a workout runs there is only the ride screen (/workout), without the sidebar, so the
 * ride can't be left by accident; the app comes back once it has ended.
 */
export const AppShell = () => {
  const { data: progress } = useWorkoutProgress();
  const riding = isRiding(progress);
  const onWorkoutPage = useMatch('/workout') !== null;

  if (riding && !onWorkoutPage) {
    return <Navigate to="/workout" replace />;
  }
  return (
    <Flex height="100vh" overflow="hidden">
      {!riding && <Sidebar />}
      <Box as="main" flex={1} minWidth={0} overflowY="auto">
        <Container paddingY={{ base: 4, md: 6, lg: 8 }}>
          <Outlet />
        </Container>
      </Box>
    </Flex>
  );
};
