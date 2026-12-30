import { useState } from 'react';
import { Linking, Platform, ScrollView, StyleSheet, Text, View } from 'react-native';

import { Agent, KeyField, type KeyResult, type Setup as Facts } from '../modules/agent/src';
import { BigCloud, pageStyle } from './BigCloud';
import { askToHear } from './hearing';
import { Appear, Button, Glass, Heading, SKY, Title, useColors, Words } from './look';
import { texts } from './texts';

const isIphone = Platform.OS === 'ios';

/** One step after the other. What is done gets out of the way. */
export function Setup({ setup, canHear, refresh }: { setup: Facts; canHear: boolean; refresh: () => void }) {
  const steps = [
    ...(!isIphone ? [{ name: texts.access, isDone: setup.isAllowed, page: <Access /> }] : []),
    { name: texts.microphone, isDone: canHear, page: <Microphone refresh={refresh} /> },
    { name: texts.key, isDone: setup.hasKey, page: <Key refresh={refresh} /> },
  ];
  const now = steps.findIndex((step) => !step.isDone);
  return (
    <ScrollView contentContainerStyle={pageStyle()} keyboardShouldPersistTaps="handled">
      <View style={{ alignItems: 'center', gap: 6 }}>
        <BigCloud side={150} />
        <Title>{texts.hello}</Title>
        <Words isCentered>{isIphone ? texts.iphoneSetupHint : texts.setupHint}</Words>
      </View>
      <View style={styles.progress}>
        {steps.map((step, i) => (
          <Progress key={step.name} isDone={step.isDone} isNow={i === now} />
        ))}
      </View>
      {steps[now] && (
        <Appear key={now}>
          <Glass>
            <Heading>{`${now + 1}. ${steps[now].name}`}</Heading>
            {steps[now].page}
          </Glass>
        </Appear>
      )}
      <Words>{isIphone ? `${texts.iphoneAbout} ${texts.iphone}` : texts.about}</Words>
    </ScrollView>
  );
}

function Progress({ isDone, isNow }: { isDone: boolean; isNow: boolean }) {
  const colors = useColors();
  return (
    <View style={[styles.dot, { backgroundColor: isDone || isNow ? SKY : colors.quiet, width: isNow ? 44 : 26 }]}>
      {isDone && <Text style={styles.check}>✓</Text>}
    </View>
  );
}

function Access() {
  return (
    <>
      <Words>{texts.accessWhy}</Words>
      <Button text={texts.accessOpen} onPress={() => Agent.openAccess()} />
      <Words>{texts.accessBlocked}</Words>
      <Button text={texts.appInfo} kind="quiet" onPress={() => Agent.openAppInfo()} />
    </>
  );
}

function Microphone({ refresh }: { refresh: () => void }) {
  return (
    <>
      <Words>{isIphone ? texts.iphoneMicrophoneWhy : texts.microphoneWhy}</Words>
      <Button text={texts.allow} onPress={() => askToHear().then(refresh)} />
    </>
  );
}

function Key({ refresh }: { refresh: () => void }) {
  const [result, setResult] = useState<KeyResult>();
  return (
    <>
      <Words>{texts.keyWhy}</Words>
      <Button text={texts.keyGet} kind="quiet" onPress={() => Linking.openURL('https://aistudio.google.com/apikey')} />
      <KeyField
        style={{ height: 56 }}
        onResult={({ nativeEvent }) => {
          setResult(nativeEvent.result);
          refresh();
        }}
      />
      {result && <Words>{texts[result]}</Words>}
    </>
  );
}

const styles = StyleSheet.create({
  progress: { flexDirection: 'row', justifyContent: 'center', gap: 8 },
  dot: { height: 26, borderRadius: 13, alignItems: 'center', justifyContent: 'center' },
  check: { color: 'white', fontWeight: '700' },
});
