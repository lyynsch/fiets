import { Box, Button, Flex, Heading, Icon, IconButton, useBreakpointValue } from '@chakra-ui/react';
import { useState } from 'react';
import { IconType } from 'react-icons';
import {
  LuBike,
  LuBluetooth,
  LuCalendarDays,
  LuHistory,
  LuPanelLeftClose,
  LuPanelLeftOpen,
  LuUser,
} from 'react-icons/lu';
import { NavLink } from 'react-router-dom';
import { ColorModeButton } from '@/components/ui/color-mode';
import { Tooltip } from '@/components/ui/tooltip';

interface NavItem {
  to: string;
  label: string;
  icon: IconType;
}

const NAV_ITEMS: NavItem[] = [
  { to: '/workout', label: 'Workout', icon: LuBike },
  { to: '/plan', label: 'Plan', icon: LuCalendarDays },
  { to: '/history', label: 'History', icon: LuHistory },
  { to: '/device', label: 'Devices', icon: LuBluetooth },
  { to: '/profile', label: 'Profile', icon: LuUser },
];

const COLLAPSED_KEY = 'velo.sidebar.collapsed';

/** The user's choice, kept across restarts. Storage may be unavailable; the sidebar works without. */
const useCollapsedPreference = () => {
  const [collapsed, setCollapsed] = useState(() => {
    try {
      return localStorage.getItem(COLLAPSED_KEY) === 'true';
    } catch {
      return false;
    }
  });

  const toggle = () =>
    setCollapsed((current) => {
      try {
        localStorage.setItem(COLLAPSED_KEY, String(!current));
      } catch {
        // Not remembered, but still toggled.
      }
      return !current;
    });

  return [collapsed, toggle] as const;
};

/**
 * The app's navigation. Collapsed, it shows only the icons, each named in a tooltip. A narrow
 * window always shows it collapsed, leaving the room to the page.
 */
export const Sidebar = () => {
  const [collapsedByUser, toggle] = useCollapsedPreference();
  const isNarrow = useBreakpointValue({ base: true, md: false }) ?? false;
  const collapsed = collapsedByUser || isNarrow;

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
            Velo
          </Heading>
        )}
        {!isNarrow && (
          <IconButton
            aria-label={collapsed ? 'Expand sidebar' : 'Collapse sidebar'}
            variant="ghost"
            size="sm"
            onClick={toggle}>
            {collapsed ? <LuPanelLeftOpen /> : <LuPanelLeftClose />}
          </IconButton>
        )}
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
