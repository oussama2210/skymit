import { type NativeModule, requireNativeModule, requireNativeViewManager } from 'expo-modules-core';
import { Platform, type ViewProps } from 'react-native';

export type Phase =
  | 'off'
  | 'ready'
  | 'connecting'
  | 'listening'
  | 'thinking'
  | 'working'
  | 'speaking'
  | 'asking'
  | 'yourTurn'
  | 'problem';

export type Step = { text: string; mark: 'running' | 'done' | 'unsure' | 'failed' };

export type State = {
  phase: Phase;
  line: string;
  heard: string;
  said: string;
  steps: Step[];
  /** A conversation is open. It goes on until the user ends it. */
  isTalk: boolean;
  /** Another app plays something, so it does not listen. */
  isHeld: boolean;
  /** The last task can be kept, to do it again without the AI. */
  canKeep: boolean;
};

/** "do": it does the steps. "show": it shows where, and the user does them. */
export type Mode = 'do' | 'show';

/** With `talks`, it asks back, tells what it does, and listens until the user ends it. */
export type Setup = { isAllowed: boolean; hasKey: boolean; mode: Mode; talks: boolean };

export type KeyResult = 'checking' | 'saved' | 'usedUp' | 'wrong' | 'offline' | 'refused';

declare class AgentModule extends NativeModule<{ onChange(state: State): void }> {
  setup(): Setup;
  setMode(mode: Mode): void;
  setTalks(talks: boolean): void;
  deleteKey(): void;

  state(): Promise<State>;
  /** False while the user does not allow what it needs. Call it only while the app is open. */
  begin(): Promise<boolean>;
  end(): Promise<void>;
  /** Ends only the task. An open conversation goes on. */
  stop(): Promise<void>;
  endTalk(): Promise<void>;
  listen(): Promise<void>;
  ask(wish: string): Promise<void>;

  /** The names of the tasks that work again without the AI. */
  kept(): string[];
  keep(): Promise<void>;
  again(name: string): Promise<void>;
  forget(name: string): void;

  /** Only on Android. */
  openAccess(): void;
  openAppInfo(): void;
  look(): Promise<string | null>;

  /** Only on iPhone. */
  canHear(): Promise<boolean>;
  askToHear(): Promise<boolean>;
}

export const Agent = requireNativeModule<AgentModule>('SkymittAgent');

/** The key stays in Kotlin. Only the result comes back. */
export const KeyField = requireNativeViewManager<
  ViewProps & { onResult: (event: { nativeEvent: { result: KeyResult } }) => void }
>('SkymittAgent');

/** The living cloud, the same as over the other apps. Null on iPhone. */
export const NativeCloud =
  Platform.OS === 'android' ? requireNativeViewManager<ViewProps>('SkymittAgent', 'Cloud') : null;
