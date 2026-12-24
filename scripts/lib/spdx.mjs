// Reads the license expression of a package, such as `MIT OR (Apache-2.0 AND ISC)`.

/** Older packages write `MIT/Apache-2.0` for a choice. */
const words = (text) => text.replaceAll("/", " OR ").match(/\(|\)|[^\s()]+/g) ?? [];

/**
 * Whether `accepts` allows the license. Of a choice one is enough, and of a combination each part
 * is needed. Throws when the text is not an expression, so that nothing passes by being unreadable.
 */
export function allowed(text, accepts) {
  const rest = words(text);
  const unreadable = () => new Error(`"${text}" is not a license expression`);

  function one() {
    const word = rest.shift();
    if (word === "(") {
      const inside = either();
      if (rest.shift() !== ")") throw unreadable();
      return inside;
    }
    if (!word || [")", "OR", "AND", "WITH"].includes(word)) throw unreadable();
    if (rest[0] !== "WITH") return accepts(word);
    rest.shift();
    const exception = rest.shift();
    if (!exception) throw unreadable();
    return accepts(`${word} WITH ${exception}`);
  }
  function both() {
    let result = one();
    while (rest[0] === "AND") {
      rest.shift();
      // Read before it is combined, so the rest of the text is always looked at.
      const next = one();
      result = result && next;
    }
    return result;
  }
  function either() {
    let result = both();
    while (rest[0] === "OR") {
      rest.shift();
      const next = both();
      result = result || next;
    }
    return result;
  }

  const result = either();
  if (rest.length > 0) throw unreadable();
  return result;
}
