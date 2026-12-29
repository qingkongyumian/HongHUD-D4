import fs from 'node:fs';
import path from 'node:path';
import zlib from 'node:zlib';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(__dirname, '..', '..');
const catalogPath = path.join(repoRoot, 'data', 'import-catalog.json.gz');
const outPath = path.join(repoRoot, 'data', 'enchant_pools.json');
const writeMode = process.argv.includes('--write');

const CLASSES = [
  'Sorcerer',
  'Druid',
  'Barbarian',
  'Rogue',
  'Necromancer',
  'Spiritborn',
  'Paladin',
  'Warlock',
];

const ITEM_TYPES = [
  'Helm',
  'ChestArmor',
  'Gloves',
  'Legs',
  'Boots',
  'Amulet',
  'Ring',
  'Sword',
  'Sword2H',
  'Axe',
  'Axe2H',
  'Mace',
  'Mace2H',
  'Staff',
  'Wand',
  'Bow',
  'Crossbow2H',
  'Dagger',
  'Polearm',
  'Quarterstaff',
  'Focus',
  'DruidOffhand',
  'Scythe',
  'Scythe2H',
  'Flail',
  'Shield',
  'Glaive',
];

function cleanLabel(desc) {
  return String(desc || '')
    .replace(/\{[^}]+\}/g, '')
    .replace(/\[[^\]]+\]/g, '')
    .replace(/[+%×x\s]+/g, ' ')
    .replace(/^\s*[-–—]+\s*/, '')
    .trim();
}

const cat = JSON.parse(zlib.gunzipSync(fs.readFileSync(catalogPath)).toString('utf8'));
const plain = Object.values(cat.affix || {}).filter(
  (a) =>
    a &&
    !a.tempered &&
    Number(a.weight) > 0 &&
    Array.isArray(a.itemType) &&
    a.itemType.length > 0 &&
    typeof a.key === 'string' &&
    !a.key.startsWith('Tempered_') &&
    !a.key.startsWith('UNIQUE_') &&
    !a.key.startsWith('UBERUNIQUE_') &&
    !a.key.startsWith('INHERENT_') &&
    !a.key.startsWith('Talisman_')
);

const pools = {};
for (const cls of CLASSES) {
  const byType = {};
  for (const itemType of ITEM_TYPES) {
    const matched = plain.filter(
      (a) =>
        a.itemType.includes(itemType) &&
        (!Array.isArray(a.charType) || a.charType.length === 0 || a.charType.includes(cls))
    );
    if (!matched.length) continue;
    const totalWeight = matched.reduce((sum, a) => sum + Number(a.weight || 0), 0);
    const affixes = matched
      .map((a) => ({
        key: a.key,
        label: cleanLabel(a.desc || a.key),
        weight: Number(a.weight || 0),
      }))
      .sort((a, b) => b.weight - a.weight || a.key.localeCompare(b.key));
    byType[itemType] = { poolSize: affixes.length, totalWeight, affixes };
  }
  pools[cls] = byType;
}

const payload = JSON.stringify({ version: '74542-s16', pools });
console.log(
  `Enchant pools built: ${CLASSES.length} classes, ${plain.length} plain affixes, ${(Buffer.byteLength(payload) / 1024).toFixed(1)} KB`
);

if (writeMode) {
  fs.writeFileSync(outPath, payload + '\n', 'utf8');
  console.log(`Wrote ${outPath}`);
} else {
  console.log('Dry run complete. Pass --write to update data/enchant_pools.json.');
}
