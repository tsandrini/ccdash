/**
 * Every place a word is in an element, also where its letters are spread
 * over several nodes, as in coloured code.
 *
 * @param word - In lower case, not empty.
 */
export function rangesIn(el: Element, word: string): Range[] {
	const nodes: { node: Node; from: number }[] = [];
	let text = '';
	const walker = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
	for (let node = walker.nextNode(); node; node = walker.nextNode()) {
		nodes.push({ node, from: text.length });
		text += node.textContent ?? '';
	}
	const low = text.toLowerCase();
	// NOTE: a few letters are longer in lower case: no telling where then
	if (low.length !== text.length) return [];
	const out: Range[] = [];
	for (let i = low.indexOf(word); i >= 0; i = low.indexOf(word, i + word.length)) {
		const end = i + word.length;
		const first = nodes.findLast((n) => n.from <= i)!;
		const last = nodes.findLast((n) => n.from < end)!;
		const range = new Range();
		range.setStart(first.node, i - first.from);
		range.setEnd(last.node, end - last.from);
		out.push(range);
	}
	return out;
}
