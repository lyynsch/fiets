import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { invoke } from '@tauri-apps/api/core';
import { DateFormat, EMPTY_PROFILE, UserProfile } from './profile.models';

const PROFILE_KEY = ['userProfile'];

/** The saved profile, null before the first save (`get_user_profile`). */
export const useUserProfile = () =>
  useQuery({
    queryKey: PROFILE_KEY,
    queryFn: () => invoke<UserProfile | null>('get_user_profile'),
  });

/** How the rider wants dates written, for `formatDate` and the like. */
export const useDateFormat = (): DateFormat =>
  useUserProfile().data?.dateFormat ?? EMPTY_PROFILE.dateFormat;

/** Saves the profile; the cached one becomes what was saved. */
export const useSaveUserProfile = () => {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (profile: UserProfile) => invoke<UserProfile>('save_user_profile', { profile }),
    onSuccess: (saved) => queryClient.setQueryData(PROFILE_KEY, saved),
  });
};
