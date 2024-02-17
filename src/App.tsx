import { Center, Flex, Grid, GridItem, Heading } from '@chakra-ui/react';
import { Outlet } from 'react-router';

import { Link as ReactRouterLink } from 'react-router-dom';
import { Link } from '@chakra-ui/react';

const App = () => {
  return (
    <Grid
      templateAreas={`"header"
                      "main"`}
      gridTemplateRows="50px 1fr"
      h="100vh">
      <GridItem area="header" w="100vw" paddingLeft={8} paddingTop={4} paddingBottom={4}>
        <Flex columnGap={8}>
          <Center>
            <Heading size="m">Velo</Heading>
          </Center>
          <Center>
            <Link as={ReactRouterLink} to="/device">
              Device
            </Link>
          </Center>
          <Center>
            <Link as={ReactRouterLink} to="/workout">
              Workout
            </Link>
          </Center>
        </Flex>
      </GridItem>
      <GridItem area="main" padding={8}>
        <Outlet />
      </GridItem>
    </Grid>
  );
};

export default App;
