import { Center, Flex, Grid, GridItem, Heading } from '@chakra-ui/react';
import { Outlet } from 'react-router';

import { Link } from 'react-router-dom';
import { Link as ChakraLink } from '@chakra-ui/react';
import { Toaster, toaster } from '@/components/ui/toaster';
import { AppError } from '@/errors';
import { useTauriEvent } from '@/useTauriEvent';

const App = () => {
  // Errors from background tasks (APP_ERROR in src-tauri/src/app/events.rs) have no invoke to
  // reject, so they are shown here, whatever page is open.
  useTauriEvent<AppError>('app_error', (error) => {
    console.error(`Background error (${error.kind}): ${error.message}`);
    toaster.create({
      type: 'error',
      title: 'Something went wrong',
      description: error.message,
    });
  });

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
