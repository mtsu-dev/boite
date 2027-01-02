/**
 * A date as `Intl` writes it, but for the first of a month in French: « 1er janvier », where `Intl` says "1 janvier".
 * Every date with its month in letters goes through it.
 */
export class DateFormat {
  #intl: Intl.DateTimeFormat;
  #french: boolean;

  constructor(locale: string, options: Intl.DateTimeFormatOptions) {
    this.#intl = new Intl.DateTimeFormat(locale, options);
    this.#french = locale.startsWith('fr');
  }

  format(date: Date | number): string {
    const text = this.#intl.format(date);
    return this.#french ? text.replace(/(^|\s)1(?=\s\p{L}{3})/u, (_, before: string) => `${before}1er`) : text;
  }
}

/** A day of the month on its own, as the language counts it. */
export const dayOfMonth = (locale: string, day: number) => day === 1 && locale.startsWith('fr') ? '1er' : String(day);
