import { useCallback, useEffect, useState } from 'react';
import { AccessibilityInfo, AppState, BackHandler, KeyboardAvoidingView, StatusBar, useColorScheme, View } from 'react-native';

import { Agent, type State } from '../modules/agent/src';
import { canHear as mayHear } from './hearing';
import { Home } from './Home';
import { Look, Sky } from './look';
import { Settings } from './Settings';
import { Setup } from './Setup';

const REST: State = { phase: 'off', line: '', heard: '', said: '', steps: [], isTalk: false, isHeld: false, canKeep: false };

export default function App() {
  const isDark = useColorScheme() === 'dark';
  const [isCalm, setCalm] = useState(false);
  const [setup, setSetup] = useState(() => Agent.setup());
  const [canHear, setCanHear] = useState<boolean>();
  const [state, setState] = useState(REST);
  const [isInSettings, setInSettings] = useState(false);

  const refresh = useCallback(() => {
    setSetup(Agent.setup());
    mayHear().then(setCanHear);
    Agent.state().then(setState);
    AccessibilityInfo.isReduceMotionEnabled().then(setCalm);
  }, []);

  useEffect(() => {
    refresh();
    const change = Agent.addListener('onChange', setState);
    // The user comes back from the settings of the phone.
    const back = AppState.addEventListener('change', (now) => now === 'active' && refresh());
    return () => {
      change.remove();
      back.remove();
    };
  }, [refresh]);

  useEffect(() => {
    if (!isInSettings) return;
    const back = BackHandler.addEventListener('hardwareBackPress', () => {
      setInSettings(false);
      return true;
    });
    return () => back.remove();
  }, [isInSettings]);

  const isReady = setup.isAllowed && canHear && setup.hasKey;
  return (
    <Look.Provider value={{ isDark, isCalm }}>
      <StatusBar barStyle={isDark ? 'light-content' : 'dark-content'} />
      <View style={{ flex: 1 }}>
        <Sky />
        <KeyboardAvoidingView behavior="padding" style={{ flex: 1 }}>
          {/* Until we know about the microphone, which takes a moment. */}
          {canHear === undefined ? null : !isReady ? (
            <Setup setup={setup} canHear={canHear} refresh={refresh} />
          ) : isInSettings ? (
            <Settings setup={setup} refresh={refresh} onClose={() => setInSettings(false)} />
          ) : (
            <Home state={state} refresh={refresh} onSettings={() => setInSettings(true)} />
          )}
        </KeyboardAvoidingView>
      </View>
    </Look.Provider>
  );
}
