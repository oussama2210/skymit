import { useContext, useEffect, useRef } from 'react';
import { Animated, Easing, Image, StatusBar, StyleSheet, View } from 'react-native';

import { NativeCloud } from '../modules/agent/src';
import { Look, SKY } from './look';

/** Room for the clock of the phone and for our own cloud, which sits at the top. */
export const TOP = (StatusBar.currentHeight ?? 50) + 12;

export const pageStyle = () => ({ flexGrow: 1, padding: 20, paddingTop: TOP + 64, paddingBottom: 40, gap: 18 }) as const;

/** The cloud that is also a mitten. With `isLoud`, rings go out from it. */
export function BigCloud({ side, isLoud = false }: { side: number; isLoud?: boolean }) {
  const { isCalm } = useContext(Look);
  const float = useRef(new Animated.Value(0)).current;
  const ring = useRef(new Animated.Value(0)).current;

  useEffect(() => {
    if (isCalm) return;
    const half = { duration: 2_200, easing: Easing.inOut(Easing.sin), useNativeDriver: true };
    const move = Animated.loop(
      Animated.sequence([Animated.timing(float, { toValue: 1, ...half }), Animated.timing(float, { toValue: 0, ...half })]),
    );
    move.start();
    return () => move.stop();
  }, [float, isCalm]);

  useEffect(() => {
    if (!isLoud || isCalm) return;
    ring.setValue(0);
    const move = Animated.loop(Animated.timing(ring, { toValue: 1, duration: 2_400, easing: Easing.linear, useNativeDriver: true }));
    move.start();
    return () => move.stop();
  }, [ring, isLoud, isCalm]);

  const up = { transform: [{ translateY: float.interpolate({ inputRange: [0, 1], outputRange: [5, -7] }) }] };
  return (
    <View style={{ width: side, height: side }}>
      {isLoud && [0, 0.5].map((start) => <Ring key={start} way={Animated.modulo(Animated.add(ring, start), 1)} />)}
      <Animated.View style={[StyleSheet.absoluteFill, up]}>
        {NativeCloud ? (
          <NativeCloud style={StyleSheet.absoluteFill} />
        ) : (
          <Image source={require('../assets/cloud.png')} style={{ width: side, height: side }} />
        )}
      </Animated.View>
    </View>
  );
}

function Ring({ way }: { way: Animated.AnimatedInterpolation<number> }) {
  const look = {
    opacity: way.interpolate({ inputRange: [0, 0.15, 1], outputRange: [0, 0.5, 0] }),
    transform: [{ scale: way.interpolate({ inputRange: [0, 1], outputRange: [0.62, 1.25] }) }],
  };
  return <Animated.View style={[StyleSheet.absoluteFill, styles.ring, look]} />;
}

const styles = StyleSheet.create({ ring: { borderRadius: 999, borderWidth: 2.5, borderColor: SKY } });
