import { useEffect, useState } from 'react';
import { Image, Keyboard, Platform, ScrollView, StyleSheet, Text, TextInput, View } from 'react-native';

import { Agent, type State, type Step } from '../modules/agent/src';
import { BigCloud, pageStyle, TOP } from './BigCloud';
import { Appear, Button, CORAL, Glass, Heading, Press, SKY, Title, useColors, Words } from './look';
import { texts } from './texts';

const MARKS: Record<Step['mark'], string> = { running: '•', done: '✓', unsure: '✓', failed: '✗' };

/** Talk, type, or do something again. */
export function Home({ state, refresh, onSettings }: { state: State; refresh: () => void; onSettings: () => void }) {
  const [kept, setKept] = useState<string[]>([]);
  useEffect(() => setKept(Agent.kept()), [state.canKeep]);
  const isBusy = state.phase !== 'off' && state.phase !== 'ready' && state.phase !== 'problem';
  const hasTalk = state.heard !== '' || state.said !== '' || state.steps.length > 0;

  /** The cloud over the other apps has to be there first. */
  const run = async (action: () => Promise<void>) => {
    if (state.phase === 'off' && !(await Agent.begin())) return refresh();
    await action();
  };
  const tap = () => {
    if (!isBusy || state.isHeld) run(() => Agent.listen());
    else if (state.phase !== 'listening') Agent.stop();
  };

  return (
    <View style={{ flex: 1 }}>
      <ScrollView contentContainerStyle={[pageStyle(), { paddingTop: TOP + 74 }]} keyboardShouldPersistTaps="handled">
        <View style={styles.middle}>
          <Press onPress={tap} label={isBusy ? texts.stop : texts.talk}>
            <BigCloud side={hasTalk ? 150 : 216} isLoud={state.phase === 'listening' && !state.isHeld} />
          </Press>
          <Title>{titleOf(state)}</Title>
          <Words isCentered>{hintOf(state)}</Words>
        </View>

        {isBusy && (
          <View style={styles.row}>
            {state.phase !== 'listening' && state.phase !== 'connecting' && (
              <View style={{ flex: 1 }}>
                <Button text={texts.stop} kind="stop" onPress={() => Agent.stop()} />
              </View>
            )}
            {state.isTalk && (
              <View style={{ flex: 1 }}>
                <Button text={texts.endTalk} kind="quiet" onPress={() => Agent.endTalk()} />
              </View>
            )}
          </View>
        )}

        {hasTalk && <Conversation state={state} />}

        {state.canKeep && (
          <Appear>
            <Glass>
              <Heading>{texts.keepTitle}</Heading>
              <Words>{texts.keepWhy}</Words>
              <Button text={texts.keep} onPress={() => Agent.keep()} />
            </Glass>
          </Appear>
        )}

        {!isBusy && kept.length > 0 && (
          <Appear>
            <Glass>
              <Heading>{texts.again}</Heading>
              {kept.map((name) => (
                <Kept
                  key={name}
                  name={name}
                  onRun={() => run(() => Agent.again(name))}
                  onForget={() => {
                    Agent.forget(name);
                    setKept(Agent.kept());
                  }}
                />
              ))}
            </Glass>
          </Appear>
        )}

        {!isBusy && !hasTalk && (
          <View style={styles.ideas}>
            {(Platform.OS === 'ios' ? texts.iphoneIdeas : texts.ideas).map((idea, i) => (
              <Appear key={idea} delay={120 + i * 80}>
                <Idea text={idea} onPress={() => run(() => Agent.ask(idea))} />
              </Appear>
            ))}
          </View>
        )}

        {state.phase !== 'off' && !isBusy && (
          <Button text={texts.hideCloud} kind="quiet" onPress={() => Agent.end()} />
        )}
        {Platform.OS === 'ios' && <Words isCentered>{texts.iphone}</Words>}
      </ScrollView>
      <Wish onSend={(wish) => run(() => Agent.ask(wish))} />
      <View style={styles.head} pointerEvents="box-none">
        <View style={styles.name}>
          <Image source={require('../assets/cloud.png')} style={{ width: 34, height: 34 }} />
        </View>
        <Press onPress={onSettings} label={texts.settings}>
          <Glass isTouchable style={styles.chip}>
            <ChipText text={texts.settings} />
          </Glass>
        </Press>
      </View>
    </View>
  );
}

function titleOf({ phase, line, isHeld }: State): string {
  switch (phase) {
    case 'listening':
      return isHeld ? texts.held : texts.listening;
    case 'connecting':
      return texts.connecting;
    case 'thinking':
      return texts.thinking;
    case 'working':
      return line || texts.working;
    case 'speaking':
      return texts.speaking;
    case 'asking':
      return texts.asking;
    case 'yourTurn':
      return texts.yourTurn;
    case 'problem':
      return texts.problem;
    default:
      return texts.what;
  }
}

function hintOf({ phase, line, isHeld }: State): string {
  if (phase === 'problem') return line;
  if (phase === 'listening') return isHeld ? texts.heldWhy : line || texts.listeningHint;
  if (phase === 'off' || phase === 'ready') return line || texts.tapHint;
  return phase === 'asking' || phase === 'yourTurn' ? line : texts.stopHint;
}

function Conversation({ state }: { state: State }) {
  const colors = useColors();
  return (
    <Appear>
      <Glass>
        {state.heard !== '' && (
          <View style={styles.you}>
            <Text style={styles.youText}>{state.heard}</Text>
          </View>
        )}
        {state.steps.map((step, i) => (
          <Appear key={i}>
            <View style={styles.step}>
              <Text style={[styles.mark, { color: step.mark === 'failed' ? CORAL : colors.link }]}>{MARKS[step.mark]}</Text>
              <Text style={[styles.stepText, { color: colors.soft }]}>{step.text}</Text>
            </View>
          </Appear>
        ))}
        {state.said !== '' && <Text style={[styles.said, { color: colors.text }]}>{state.said}</Text>}
      </Glass>
    </Appear>
  );
}

function Kept({ name, onRun, onForget }: { name: string; onRun: () => void; onForget: () => void }) {
  const colors = useColors();
  return (
    <View style={styles.kept}>
      <Press onPress={onRun} style={{ flex: 1 }}>
        <View style={styles.keptName}>
          <Text style={[styles.play, { color: colors.link }]}>▶</Text>
          <Text style={[styles.stepText, { color: colors.text }]} numberOfLines={2}>
            {name}
          </Text>
        </View>
      </Press>
      <Press onPress={onForget} label={`${texts.forget}: ${name}`}>
        <Text style={[styles.forget, { color: colors.soft }]}>✕</Text>
      </Press>
    </View>
  );
}

function Idea({ text, onPress }: { text: string; onPress: () => void }) {
  return (
    <Press onPress={onPress}>
      <Glass isTouchable style={styles.chip}>
        <ChipText text={text} />
      </Glass>
    </Press>
  );
}

function ChipText({ text }: { text: string }) {
  return <Text style={[styles.chipText, { color: useColors().text }]}>{text}</Text>;
}

/** For places where talking does not fit. */
function Wish({ onSend }: { onSend: (wish: string) => void }) {
  const colors = useColors();
  const [wish, setWish] = useState('');
  const send = () => {
    if (!wish.trim()) return;
    onSend(wish.trim());
    setWish('');
    Keyboard.dismiss();
  };
  return (
    <View style={styles.foot}>
      <Glass style={styles.wish}>
        <TextInput
          style={[styles.field, { color: colors.text }]}
          placeholder={texts.typeHere}
          placeholderTextColor={colors.soft}
          value={wish}
          onChangeText={setWish}
          onSubmitEditing={send}
          returnKeyType="send"
        />
        <Press onPress={send} label={texts.send}>
          <View style={[styles.send, { opacity: wish.trim() ? 1 : 0.45 }]}>
            <Text style={styles.sendText}>↑</Text>
          </View>
        </Press>
      </Glass>
    </View>
  );
}

const styles = StyleSheet.create({
  middle: { alignItems: 'center', gap: 8 },
  row: { flexDirection: 'row', gap: 12 },
  ideas: { alignItems: 'center', gap: 10 },
  head: { position: 'absolute', top: TOP, left: 16, right: 16, flexDirection: 'row', justifyContent: 'space-between', alignItems: 'center' },
  name: { flexDirection: 'row', alignItems: 'center', gap: 8 },
  chip: { paddingVertical: 0, paddingHorizontal: 18, minHeight: 48, borderRadius: 24, justifyContent: 'center' },
  chipText: { fontSize: 15, fontWeight: '600' },
  you: { alignSelf: 'flex-end', maxWidth: '88%', backgroundColor: '#0f6fc6', borderRadius: 20, borderBottomRightRadius: 6, paddingVertical: 10, paddingHorizontal: 15 },
  youText: { color: 'white', fontSize: 16, lineHeight: 22 },
  said: { fontSize: 17, lineHeight: 24 },
  step: { flexDirection: 'row', gap: 10 },
  mark: { width: 16, fontSize: 15, fontWeight: '800', textAlign: 'center', lineHeight: 21 },
  stepText: { flex: 1, fontSize: 15, lineHeight: 21 },
  kept: { flexDirection: 'row', alignItems: 'center' },
  keptName: { flexDirection: 'row', alignItems: 'center', gap: 12, minHeight: 48 },
  play: { fontSize: 15 },
  forget: { fontSize: 17, padding: 14 },
  foot: { paddingHorizontal: 14, paddingBottom: 26, paddingTop: 6 },
  wish: { flexDirection: 'row', alignItems: 'center', padding: 5, paddingLeft: 18, borderRadius: 32 },
  field: { flex: 1, fontSize: 16, minHeight: 48, paddingVertical: 8 },
  send: { width: 48, height: 48, borderRadius: 24, backgroundColor: SKY, alignItems: 'center', justifyContent: 'center' },
  sendText: { color: 'white', fontSize: 22, fontWeight: '700' },
});
