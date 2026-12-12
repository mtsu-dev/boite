/** Right-to-left letters, which would otherwise pull the tag beside a name into their run. */
const RTL = /[֐-ࣿיִ-﷿ﹰ-﻿]/;

/** A name with right-to-left letters isolated from the words around it, so "(you)" stays after it in the sentence's own direction. */
export function isolated(name: string): string {
  return RTL.test(name) ? `⁨${name}⁩` : name;
}
