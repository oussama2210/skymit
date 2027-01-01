// A phone takes an update only with a higher number, so 0.2.1 becomes 201.
module.exports = (config) => {
  const [major, minor, patch] = config.version.split('.').map(Number);
  const number = major * 10000 + minor * 100 + patch;
  config.android = { ...config.android, versionCode: number };
  config.ios = { ...config.ios, buildNumber: String(number) };
  return config;
};
