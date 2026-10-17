import { Center, Flex, Grid, GridItem, Heading } from '@chakra-ui/react';
import { listen } from '@tauri-apps/api/event';
import { useEffect } from 'react';
import { Outlet } from 'react-router';

import { Link } from 'react-router-dom';
import { Link as ChakraLink } from '@chakra-ui/react';
import { Toaster, toaster } from '@/components/ui/toaster';
import { AppError } from '@/errors';

const App = () => {
  // Errors from background tasks (APP_ERROR in src-tauri/src/events.rs) have no invoke to
  // reject, so they are shown here, whatever page is open.
  useEffect(() => {
    const unlisten = listen<AppError>('app_error', (e) => {
      console.error(`Background error (${e.payload.kind}): ${e.payload.message}`);
      toaster.create({
        type: 'error',
        title: 'Something went wrong',
        description: e.payload.message,
      });
    });
    return () => {
      unlisten.then((f) => f());
    };
  }, []);

  return (
    <Grid
      templateAreas={`"header"
                      "main"`}
      gridTemplateRows="50px 1fr"
      h="100vh"
    >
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
