import { Box, Button, Flex, Heading, Icon, IconButton } from '@chakra-ui/react';
import { LuPanelLeftClose, LuPanelLeftOpen } from 'react-icons/lu';
import { NavLink } from 'react-router-dom';
import { ColorModeButton } from '@/components/ui/color-mode';
import { Tooltip } from '@/components/ui/tooltip';
import { useStoredState } from '@/useStoredState';
import { NAV_ITEMS, NavItem } from './navItems';

const isBoolean = (value: string): value is 'true' | 'false' =>
  value === 'true' || value === 'false';

/** The user's choice, kept across restarts. */
const useCollapsedPreference = () => {
  const [collapsed, setCollapsed] = useStoredState('fiets.sidebar.collapsed', 'false', isBoolean);
  const toggle = () => setCollapsed(collapsed === 'true' ? 'false' : 'true');
  return [collapsed === 'true', toggle] as const;
};

/**
 * The app's navigation in a wide window (a narrow one has the BottomNav). Collapsed, it shows
 * only the icons, each named in a tooltip. While riding it is hidden.
 */
export const Sidebar = () => {
  const [collapsed, toggle] = useCollapsedPreference();

  return (
    <Flex
      as="nav"
      aria-label="Main"
      direction="column"
      gap={1}
      width={collapsed ? '16' : '60'}
      flexShrink={0}
      height="full"
      padding={3}
      bg="bg.subtle"
      borderRightWidth="1px"
      transition="width 0.2s">
      <Flex
        alignItems="center"
        justifyContent={collapsed ? 'center' : 'space-between'}
        minHeight={10}
        marginBottom={4}>
        {!collapsed && (
          <Heading size="lg" paddingStart={2}>
            Fiets
          </Heading>
        )}
        <IconButton
          aria-label={collapsed ? 'Expand sidebar' : 'Collapse sidebar'}
          variant="ghost"
          size="sm"
          onClick={toggle}>
          {collapsed ? <LuPanelLeftOpen /> : <LuPanelLeftClose />}
        </IconButton>
      </Flex>
      {NAV_ITEMS.map((item) => (
        <SidebarLink key={item.to} item={item} collapsed={collapsed} />
      ))}
      <Box flex={1} />
      <Flex justifyContent={collapsed ? 'center' : 'flex-start'}>
        <ColorModeButton />
      </Flex>
    </Flex>
  );
};

const SidebarLink = ({ item, collapsed }: { item: NavItem; collapsed: boolean }) => (
  <Tooltip content={item.label} positioning={{ placement: 'right' }} disabled={!collapsed}>
    <Button
      asChild
      variant="ghost"
      justifyContent={collapsed ? 'center' : 'flex-start'}
      paddingX={collapsed ? 0 : 3}
      gap={3}
      color="fg.muted"
      _currentPage={{ bg: 'bg.emphasized', color: 'fg' }}>
      <NavLink to={item.to} aria-label={collapsed ? item.label : undefined}>
        <Icon as={item.icon} boxSize={5} />
        {!collapsed && item.label}
      </NavLink>
    </Button>
  </Tooltip>
);
