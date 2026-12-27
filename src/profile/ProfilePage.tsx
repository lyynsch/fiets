import { Flex, Tabs } from '@chakra-ui/react';
import { NavLink, Outlet, useLocation } from 'react-router-dom';
import { Page } from '@/layout';

/** The profile's subpages, each a route under /profile. */
const TABS = [
  { to: '/profile', label: 'Personal' },
  { to: '/profile/sync', label: 'Sync' },
  { to: '/profile/data', label: 'Data' },
];

/** The profile: a tab per subpage, the subpage's route below them. */
export const ProfilePage = () => {
  const { pathname } = useLocation();
  const current = TABS.find((tab) => tab.to === pathname.replace(/\/$/, ''))?.to ?? TABS[0].to;

  return (
    <Page title="Profile">
      <Flex direction="column" gap={6} maxWidth="md">
        <Tabs.Root value={current} variant="line">
          <Tabs.List>
            {TABS.map((tab) => (
              <Tabs.Trigger key={tab.to} value={tab.to} asChild>
                <NavLink to={tab.to} end>
                  {tab.label}
                </NavLink>
              </Tabs.Trigger>
            ))}
          </Tabs.List>
        </Tabs.Root>
        <Outlet />
      </Flex>
    </Page>
  );
};
