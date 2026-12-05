import { IconType } from 'react-icons';
import { LuBluetooth, LuCalendarDays, LuLibrary, LuUser } from 'react-icons/lu';

export interface NavItem {
  to: string;
  label: string;
  icon: IconType;
}

/**
 * The app's pages, in the sidebar and the bottom navigation. The workout page isn't one of
 * them: Ride in the library or the calendar opens it.
 */
export const NAV_ITEMS: NavItem[] = [
  { to: '/calendar', label: 'Calendar', icon: LuCalendarDays },
  { to: '/library', label: 'Library', icon: LuLibrary },
  { to: '/device', label: 'Devices', icon: LuBluetooth },
  { to: '/profile', label: 'Profile', icon: LuUser },
];
