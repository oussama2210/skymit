import { PermissionsAndroid, Platform } from 'react-native';

import { Agent } from '../modules/agent/src';

const { RECORD_AUDIO, POST_NOTIFICATIONS } = PermissionsAndroid.PERMISSIONS;

/** Whether the user allows the microphone. */
export function canHear(): Promise<boolean> {
  return Platform.OS === 'android' ? PermissionsAndroid.check(RECORD_AUDIO) : Agent.canHear();
}

/** On Android also the notice, which shows that a session runs. */
export async function askToHear(): Promise<void> {
  if (Platform.OS === 'android') await PermissionsAndroid.requestMultiple([RECORD_AUDIO, POST_NOTIFICATIONS]);
  else await Agent.askToHear();
}
