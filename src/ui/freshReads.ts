/** What the toolkit screens may still show without reading again. */
export const completeReads = new Map<string, { asked: string; at: number }>();

/** Something changed, so every screen reads again when next opened. */
export const forgetFreshReads = () => completeReads.clear();
