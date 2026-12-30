// Fits the Android build to a computer with little memory, and keeps Gradle from
// fetching parts of the Android SDK without a question.
const { withAppBuildGradle, withGradleProperties, withProjectBuildGradle } = require('expo/config-plugins');

// The one that we test with. React Native itself is built with 27.1.
const NDK = '29.0.13113456';

const PROPERTIES = {
  'android.builder.sdkDownload': 'false',
  'org.gradle.jvmargs': '-Xmx2048m -XX:MaxMetaspaceSize=768m',
  'org.gradle.parallel': 'false',
  'org.gradle.workers.max': '2',
  'kotlin.compiler.execution.strategy': 'in-process',
};

// The template signs with a key that everybody has, so anybody could make an "update"
// of our app. SKYMITT_SIGNING is a folder outside the repository with our own key.
// Without it, such as on GitHub, the app is only for testing.
const OWN_KEY = `
        def folder = System.getenv('SKYMITT_SIGNING')
        if (folder) {
            own {
                storeFile new File(folder, 'skymitt.p12')
                storePassword new File(folder, 'password.txt').text.trim()
                keyAlias 'skymitt'
                keyPassword storePassword
            }
        }`;

function withOwnKey(config) {
  return withAppBuildGradle(config, (config) => {
    if (config.modResults.contents.includes('SKYMITT_SIGNING')) return config;
    const [before, release] = config.modResults.contents.split(/(?<=\n        release \{\n)/);
    if (!release || !before.includes('signingConfigs {')) throw new Error('The template of Expo has changed. Fix withOwnKey.');
    config.modResults.contents =
      before.replace('signingConfigs {', (start) => start + OWN_KEY) +
      release.replace('signingConfig signingConfigs.debug', "signingConfig signingConfigs.findByName('own') ?: signingConfigs.debug");
    return config;
  });
}

module.exports = (config) => {
  config = withOwnKey(config);
  config = withGradleProperties(config, (config) => {
    const others = config.modResults.filter((item) => !(item.key in PROPERTIES));
    const ours = Object.entries(PROPERTIES).map(([key, value]) => ({ type: 'property', key, value }));
    config.modResults = [...others, ...ours];
    return config;
  });
  return withProjectBuildGradle(config, (config) => {
    const line = `ext.ndkVersion = "${NDK}"\n`;
    if (!config.modResults.contents.startsWith(line)) config.modResults.contents = line + config.modResults.contents;
    return config;
  });
};
