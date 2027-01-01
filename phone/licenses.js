// Collects the licences of everything from npm that is built into the app, because they
// ask to be passed on: node licenses.js > file
const { execSync } = require('child_process');
const fs = require('fs');
const path = require('path');

const folders = execSync('npm ls --omit=dev --all --parseable', { encoding: 'utf8', maxBuffer: 1 << 26 });
console.log('Skymitt for phones is built with these packages.\n');
for (const folder of new Set(folders.trim().split(/\r?\n/).slice(1))) {
  const { name, version, license } = JSON.parse(fs.readFileSync(path.join(folder, 'package.json'), 'utf8'));
  console.log(`=== ${name} ${version} (${license})`);
  const files = fs.readdirSync(folder).filter((file) => /^(licen[cs]e|copying|notice)/i.test(file));
  for (const file of files) console.log(`\n${fs.readFileSync(path.join(folder, file), 'utf8')}`);
}
