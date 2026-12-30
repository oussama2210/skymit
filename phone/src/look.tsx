import { isLiquidGlassSupported, LiquidGlassView } from '@callstack/liquid-glass';
import { createContext, type ReactNode, useContext, useEffect, useRef } from 'react';
import { Animated, Easing, Pressable, type StyleProp, StyleSheet, Text, View, type ViewStyle } from 'react-native';

export const SKY = '#1787e8';
export const CORAL = '#e0431f';

const LIGHT = {
  sky: 'linear-gradient(180deg, #8ed1f0 0%, #cdeaf8 36%, #f3fafe 100%)',
  text: '#0a222d',
  soft: '#355766',
  link: '#0b5fa8',
  glass: 'linear-gradient(160deg, rgba(255,255,255,0.86) 0%, rgba(255,255,255,0.58) 100%)',
  edge: 'rgba(255,255,255,0.95)',
  shadow: '0px 8px 24px rgba(10, 60, 90, 0.14)',
  quiet: 'rgba(10, 34, 45, 0.08)',
  cloud: 'rgba(255,255,255,0.75)',
};
const DARK: typeof LIGHT = {
  sky: 'linear-gradient(180deg, #12496b 0%, #0a2a39 42%, #071a23 100%)',
  text: '#eaf6fb',
  soft: '#a9c6d3',
  link: '#8fd0ff',
  glass: 'linear-gradient(160deg, rgba(160,215,245,0.18) 0%, rgba(120,180,210,0.08) 100%)',
  edge: 'rgba(200,235,255,0.26)',
  shadow: '0px 8px 24px rgba(0, 0, 0, 0.35)',
  quiet: 'rgba(234, 246, 251, 0.12)',
  cloud: 'rgba(150,210,240,0.12)',
};

/** Whether it is dark, and whether the user has turned animations off. */
export const Look = createContext({ isDark: false, isCalm: false });

export const useColors = () => (useContext(Look).isDark ? DARK : LIGHT);

/**
 * A pane of glass. On iPhones with iOS 26 it is the real one of the system. No
 * other phone has that, so there we draw our own.
 */
export function Glass({ style, isTouchable, children }: { style?: StyleProp<ViewStyle>; isTouchable?: boolean; children?: ReactNode }) {
  const colors = useColors();
  const { isDark } = useContext(Look);
  const drawn = { backgroundImage: colors.glass, borderColor: colors.edge, borderWidth: 1, boxShadow: colors.shadow };
  return (
    <LiquidGlassView
      interactive={isTouchable}
      colorScheme={isDark ? 'dark' : 'light'}
      style={[styles.glass, !isLiquidGlassSupported && drawn, style]}>
      {children}
    </LiquidGlassView>
  );
}

/** Comes in gently from below. */
export function Appear({ delay = 0, style, children }: { delay?: number; style?: StyleProp<ViewStyle>; children: ReactNode }) {
  const { isCalm } = useContext(Look);
  const shown = useRef(new Animated.Value(isCalm ? 1 : 0)).current;
  useEffect(() => {
    if (!isCalm) Animated.timing(shown, { toValue: 1, duration: 360, delay, easing: Easing.out(Easing.cubic), useNativeDriver: true }).start();
  }, [shown, isCalm, delay]);
  const move = { transform: [{ translateY: shown.interpolate({ inputRange: [0, 1], outputRange: [18, 0] }) }] };
  return <Animated.View style={[{ opacity: shown }, move, style]}>{children}</Animated.View>;
}

/** Gives way under the finger. */
export function Press({ onPress, style, label, role = 'button', isChosen, children }: PressProps) {
  const size = useRef(new Animated.Value(1)).current;
  const to = (toValue: number) => Animated.spring(size, { toValue, speed: 40, bounciness: toValue === 1 ? 12 : 0, useNativeDriver: true }).start();
  return (
    <Pressable
      accessibilityRole={role}
      accessibilityLabel={label}
      accessibilityState={role === 'radio' ? { checked: isChosen } : undefined}
      onPressIn={() => to(0.94)}
      onPressOut={() => to(1)}
      onPress={onPress}
      style={style}>
      <Animated.View style={{ transform: [{ scale: size }] }}>{children}</Animated.View>
    </Pressable>
  );
}
type PressProps = {
  onPress: () => void;
  style?: StyleProp<ViewStyle>;
  label?: string;
  role?: 'button' | 'radio' | 'link';
  isChosen?: boolean;
  children: ReactNode;
};

export function Button({ text, onPress, kind = 'main' }: { text: string; onPress: () => void; kind?: 'main' | 'quiet' | 'stop' }) {
  const colors = useColors();
  const back = kind === 'main' ? { backgroundColor: '#0f6fc6' } : kind === 'stop' ? { backgroundColor: CORAL } : { backgroundColor: colors.quiet };
  return (
    <Press onPress={onPress}>
      <View style={[styles.button, back]}>
        <Text style={[styles.buttonText, { color: kind === 'quiet' ? colors.text : 'white' }]}>{text}</Text>
      </View>
    </Press>
  );
}

export function Title({ children }: { children: ReactNode }) {
  return <Text style={[styles.title, { color: useColors().text }]}>{children}</Text>;
}

export function Heading({ children }: { children: ReactNode }) {
  return <Text style={[styles.heading, { color: useColors().text }]}>{children}</Text>;
}

export function Words({ children, isCentered }: { children: ReactNode; isCentered?: boolean }) {
  return <Text style={[styles.words, { color: useColors().soft }, isCentered && { textAlign: 'center' }]}>{children}</Text>;
}

/** Two or three choices in one pane. */
export function Choice<T extends string>({ options, chosen, onChoose }: { options: [T, string][]; chosen: T; onChoose: (choice: T) => void }) {
  const colors = useColors();
  return (
    <View style={[styles.choice, { backgroundColor: colors.quiet }]}>
      {options.map(([value, text]) => (
        <Press key={value} role="radio" isChosen={value === chosen} onPress={() => onChoose(value)} style={{ flex: 1 }}>
          <View style={[styles.option, value === chosen && { backgroundColor: '#0f6fc6' }]}>
            <Text style={[styles.buttonText, { color: value === chosen ? 'white' : colors.text }]}>{text}</Text>
          </View>
        </Press>
      ))}
    </View>
  );
}

/** The sky behind everything, with clouds that drift slowly. */
export function Sky() {
  const colors = useColors();
  const { isCalm } = useContext(Look);
  const way = useRef(new Animated.Value(0)).current;
  useEffect(() => {
    if (isCalm) return;
    const there = { duration: 26_000, easing: Easing.inOut(Easing.sin), useNativeDriver: true };
    const drift = Animated.loop(
      Animated.sequence([Animated.timing(way, { toValue: 1, ...there }), Animated.timing(way, { toValue: 0, ...there })]),
    );
    drift.start();
    return () => drift.stop();
  }, [way, isCalm]);
  const moved = (from: number, to: number) => ({ transform: [{ translateX: way.interpolate({ inputRange: [0, 1], outputRange: [from, to] }) }] });
  const puff = { backgroundImage: `radial-gradient(ellipse closest-side, ${colors.cloud} 0%, rgba(255,255,255,0) 100%)` };
  return (
    <View pointerEvents="none" style={[StyleSheet.absoluteFill, { backgroundImage: colors.sky }]}>
      <Animated.View style={[styles.puff, puff, { top: 90, left: -90, width: 330, height: 150 }, moved(0, 70)]} />
      <Animated.View style={[styles.puff, puff, { top: 210, right: -120, width: 360, height: 170 }, moved(20, -60)]} />
      <Animated.View style={[styles.puff, puff, { top: 470, left: -60, width: 300, height: 130 }, moved(-30, 60)]} />
    </View>
  );
}

const styles = StyleSheet.create({
  glass: { borderRadius: 26, padding: 18, gap: 12 },
  button: { borderRadius: 26, minHeight: 52, paddingHorizontal: 22, alignItems: 'center', justifyContent: 'center' },
  buttonText: { fontSize: 16, fontWeight: '600', textAlign: 'center' },
  title: { fontSize: 27, fontWeight: '700', letterSpacing: -0.4, textAlign: 'center' },
  heading: { fontSize: 18, fontWeight: '700' },
  words: { fontSize: 15.5, lineHeight: 22 },
  choice: { flexDirection: 'row', borderRadius: 26, padding: 4 },
  option: { borderRadius: 22, minHeight: 48, paddingHorizontal: 8, alignItems: 'center', justifyContent: 'center' },
  puff: { position: 'absolute' },
});
