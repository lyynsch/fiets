import { Center, Flex, Grid, GridItem, Heading } from '@chakra-ui/react';
import { Outlet } from 'react-router';

import { Link } from 'react-router-dom';
import { Link as ChakraLink } from '@chakra-ui/react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { useEffect } from 'react';
import { Toaster, toaster } from '@/components/ui/toaster';
import { AppError, errorMessage } from '@/errors';

const showBackgroundError = (error: AppError) => {
  console.error(`Background error (${error.kind}): ${error.message}`);
  toaster.create({
    type: 'error',
    title: 'Something went wrong',
    description: error.message,
  });
};

const App = () => {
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
    <Grid
      templateAreas={`"header"
                      "main"`}
      gridTemplateRows="50px 1fr"
      h="100vh">
      <GridItem area="header" w="100vw" paddingLeft={8} paddingTop={4} paddingBottom={4}>
        <Flex columnGap={8}>
          <Center>
            <Heading size="md">Velo</Heading>
          </Center>
          <Center>
            <ChakraLink asChild>
              <Link to="/device">Device</Link>
            </ChakraLink>
          </Center>
          <Center>
            <ChakraLink asChild>
              <Link to="/workout">Workout</Link>
            </ChakraLink>
          </Center>
          <Center>
            <ChakraLink asChild>
              <Link to="/plan">Plan</Link>
            </ChakraLink>
          </Center>
          <Center>
            <ChakraLink asChild>
              <Link to="/history">History</Link>
            </ChakraLink>
          </Center>
          <Center>
            <ChakraLink asChild>
              <Link to="/profile">Profile</Link>
            </ChakraLink>
          </Center>
        </Flex>
      </GridItem>
      <GridItem area="main" padding={8}>
        <Outlet />
      </GridItem>
      <Toaster />
    </Grid>
  );
};

export default App;
