// Compares what ships with what `config/licenses.json` accepts.

import { allowed } from "./spdx.mjs";

/** The license of a package, or what was read in its license file when it names none. */
export const licenseOf = (rules, { name, license }) => license ?? rules.clarified[name]?.license;

/** The texts that a package brings, without its notices. */
export const licenseTexts = ({ texts }) => texts.filter((text) => !text.notice);

const accepts = (rules) => (name) => name in rules.accepted;

/** Whether only a license that asks for the source is left when the others are taken away. */
export function needsSource(rules, license) {
  return !allowed(license, (name) => accepts(rules)(name) && !rules.sourceOffered.includes(name));
}

/**
 * Everything that stands in the way of shipping, each as a sentence. `source` gives the text of a
 * file of ours, or null when there is none. It is asked only for what was copied into such a file.
 */
export function problemsOf(rules, { crates, packages, toolchain, source = () => null }) {
  const problems = [];
  const all = [...crates, ...packages];
  const named = (name) => all.filter((item) => item.name === name);

  for (const item of all) {
    const id = `${item.name} ${item.version}`;
    const license = licenseOf(rules, item);
    if (!license) {
      problems.push(`${id} names no license.`);
      continue;
    }
    try {
      if (!allowed(license, accepts(rules)))
        problems.push(`${id} is under ${license}, which is not accepted.`);
    } catch (error) {
      problems.push(`${id}: ${error.message}.`);
    }
    if (licenseTexts(item).length === 0 && !(item.name in rules.missingTexts))
      problems.push(`${id} comes without the text of its license.`);
    const refused = rules.refusedFeatures[item.name];
    if (refused && item.features.has(refused.feature))
      problems.push(`${id} is built with "${refused.feature}". ${refused.why}`);
  }

  // A rule that is no longer needed would hide the next problem of the same package.
  for (const name of Object.keys(rules.clarified))
    if (!named(name).some((item) => !item.license))
      problems.push(`"clarified" names ${name}, which does not need it.`);
  for (const name of Object.keys(rules.missingTexts))
    if (!named(name).some((item) => licenseTexts(item).length === 0))
      problems.push(`"missingTexts" names ${name}, which does not need it.`);

  for (const { name, version, follows } of rules.compiledIn) {
    if (follows.toolchain) {
      if (version !== toolchain)
        problems.push(`${name} is noted as ${version}, and the toolchain is ${toolchain}.`);
    } else if (follows.file) {
      // Values that were copied into a file of ours. The file says which version they are.
      const text = source(follows.file);
      if (text === null) problems.push(`${name} was copied into ${follows.file}, which is gone.`);
      else if (!text.includes(`version ${version}`))
        problems.push(
          `${name} is noted as ${version}, and ${follows.file} does not say "version ${version}".`,
        );
    } else if (!named(follows.crate).some((item) => item.version === follows.version)) {
      problems.push(
        `${name} ${version} was read in ${follows.crate} ${follows.version}, which no longer ships.`,
      );
    }
  }
  return problems;
}
