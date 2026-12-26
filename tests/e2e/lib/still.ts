/**
 * For `evaluate`: what `expression` is, as text, once it has stayed the same for 200 ms and six frames. Nothing and an
 * empty text do not count: what is not drawn yet does not stand still.
 */
export const still = (expression: string): string => `new Promise((resolve, reject) => {
  let last, since = 0, frames = 0, over = false;
  const end = setTimeout(() => { over = true; reject(new Error('never stood still: ' + ${JSON.stringify(expression)} + ', at last ' + last)); }, 10_000);
  const look = (now) => {
    if (over) return;
    const value = String((${expression}) ?? '');
    if (value !== last || !value) { last = value; since = now; frames = 0; }
    else if (++frames >= 6 && now - since >= 200) { clearTimeout(end); return resolve(value); }
    requestAnimationFrame(look);
  };
  requestAnimationFrame(look);
})`;
