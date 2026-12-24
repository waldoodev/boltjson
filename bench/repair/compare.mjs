// Runs jsonrepair over many texts. Usage: node compare.mjs FOLDER_OF_JSONREPAIR INPUT OUTPUT
// The input is a list of texts, the output a list of [result or null, microseconds].
import { readFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { pathToFileURL } from 'node:url'

const [folder, input, output] = process.argv.slice(2)
const { jsonrepair } = await import(pathToFileURL(join(folder, 'lib/esm/index.js')).href)
const texts = JSON.parse(readFileSync(input, 'utf8'))
const run = (text) => {
  const start = performance.now()
  let result = null
  try {
    result = jsonrepair(text)
  } catch {
    // It could not be repaired.
  }
  return [result, (performance.now() - start) * 1000]
}
// The first round is only there to warm up.
texts.forEach(run)
writeFileSync(output, JSON.stringify(texts.map(run)))
