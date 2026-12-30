// The first moment after a tap on the icon: our blue, instead of the picture of the template.
const { withAndroidStyles } = require('expo/config-plugins');

const SKY = '#1787e8';

module.exports = (config) =>
  withAndroidStyles(config, (config) => {
    const style = config.modResults.resources.style.find((style) => style.$.name === 'Theme.App.SplashScreen');
    if (!style) throw new Error('The template of Expo has changed. Fix start-screen.');
    const ours = { 'android:windowBackground': SKY, 'android:windowSplashScreenBackground': SKY };
    style.item = (style.item ?? []).filter((item) => !(item.$.name in ours));
    for (const [name, _] of Object.entries(ours)) style.item.push({ $: { name }, _ });
    return config;
  });
