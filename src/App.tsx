import { Center, Flex, Grid, GridItem, Heading } from '@chakra-ui/react';
import { Outlet } from 'react-router';

import { Link } from 'react-router-dom';
import { Link as ChakraLink } from '@chakra-ui/react';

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
    </Grid>
  );
};

export default App;
