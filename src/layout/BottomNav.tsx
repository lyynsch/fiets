import { Flex, Icon, Text } from '@chakra-ui/react';
import { NavLink } from 'react-router-dom';
import { NAV_ITEMS, NavItem } from './navItems';

/**
 * The app's navigation in a narrow window, a phone's: a tab per page along the bottom, where
 * the thumb reaches. The color mode follows the system's there.
 */
export const BottomNav = () => (
  <Flex as="nav" aria-label="Main" flexShrink={0} bg="bg.subtle" borderTopWidth="1px">
    {NAV_ITEMS.map((item) => (
      <BottomNavLink key={item.to} item={item} />
    ))}
  </Flex>
);

const BottomNavLink = ({ item }: { item: NavItem }) => (
  <Flex
    asChild
    flex={1}
    direction="column"
    alignItems="center"
    gap={1}
    paddingTop={2}
    paddingBottom={1.5}
    color="fg.muted"
    _currentPage={{ color: 'fg' }}
    css={{ '&[aria-current=page] .nav-icon': { bg: 'bg.emphasized' } }}>
    <NavLink to={item.to}>
      <Flex className="nav-icon" paddingX={4} paddingY={1} borderRadius="full">
        <Icon as={item.icon} boxSize={5} />
      </Flex>
      <Text textStyle="xs" fontWeight="medium">
        {item.label}
      </Text>
    </NavLink>
  </Flex>
);
