import { useState } from 'react';
import { Platform, ScrollView, View } from 'react-native';

import { Agent, type Setup } from '../modules/agent/src';
import { pageStyle } from './BigCloud';
import { Appear, Button, Choice, Glass, Heading, Title, Words } from './look';
import { texts } from './texts';

type Props = { setup: Setup; refresh: () => void; onClose: () => void };

export function Settings({ setup, refresh, onClose }: Props) {
  const [seen, setSeen] = useState('');
  return (
    <ScrollView contentContainerStyle={pageStyle()}>
      <Title>{texts.how}</Title>
      <Appear>
        <Glass>
          <Heading>{texts.talking}</Heading>
          <Choice
            options={[
              ['talks', texts.talks],
              ['quiet', texts.talksNot],
            ]}
            chosen={setup.talks ? 'talks' : 'quiet'}
            onChoose={(choice) => {
              Agent.setTalks(choice === 'talks');
              refresh();
            }}
          />
          <Words>{setup.talks ? texts.talksWhy : texts.talksNotWhy}</Words>
        </Glass>
      </Appear>
      {Platform.OS === 'android' && (
        <Appear delay={60}>
          <Glass>
            <Heading>{texts.working}</Heading>
            <Choice
              options={[
                ['do', texts.modeDo],
                ['show', texts.modeShow],
              ]}
              chosen={setup.mode}
              onChoose={(mode) => {
                Agent.setMode(mode);
                refresh();
              }}
            />
            <Words>{setup.mode === 'do' ? texts.modeDoWhy : texts.modeShowWhy}</Words>
          </Glass>
        </Appear>
      )}
      <Appear delay={120}>
        <Glass>
          <Heading>{texts.stopping}</Heading>
          <Words>{texts.stoppingWhy}</Words>
        </Glass>
      </Appear>
      <Appear delay={180}>
        <Glass>
          <Heading>{texts.key}</Heading>
          <Words>{texts.about}</Words>
          <Button
            text={texts.keyDelete}
            kind="quiet"
            onPress={() => {
              Agent.deleteKey();
              onClose();
              refresh();
            }}
          />
        </Glass>
      </Appear>
      {Platform.OS === 'android' && (
        <Appear delay={240}>
          <Glass>
            <Heading>{texts.test}</Heading>
            <Button text={texts.testButton} kind="quiet" onPress={() => Agent.look().then((text) => setSeen(text ?? ''))} />
            {seen !== '' && <Words>{seen}</Words>}
          </Glass>
        </Appear>
      )}
      <View style={{ paddingBottom: 12 }}>
        <Button text={texts.done} onPress={onClose} />
      </View>
    </ScrollView>
  );
}
