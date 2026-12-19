/** An in-app confirm, in place of `window.confirm`, which draws the OS dialog over the family look. */
export interface ConfirmRequest {
  title: string;
  body?: string;
  confirmLabel: string;
  cancelLabel: string;
  /** A second way forward between Cancel and Confirm, answered as `'alt'` by `choose`. */
  altLabel?: string;
  danger?: boolean;
  /** Keep Enter on Cancel even for a reversible choice. */
  focusCancel?: boolean;
  /** An exact name the user must enter before confirming a destructive action. */
  requiredText?: string;
  /** A plain text prompt, prefilled and selected when the dialog opens. */
  initialText?: string;
  inputLabel?: string;
  /** An optional multi-line text under the body, with its length counted against `max`: what `note` answers. */
  note?: ConfirmNote;
  /** A checkbox under the body that keeps the answer for next time, read through `decide`. Cancel never keeps it. */
  remember?: string;
}

/** The free text a confirm may carry: its label, an example, a line of help beside the count, and a limit in characters. */
export interface ConfirmNote {
  label: string;
  placeholder: string;
  hint: string;
  /** The count's words, with {count} and {max}. */
  count: string;
  max: number;
}

/** What `choose` answers: the confirm button, the second one, or Cancel, Escape and the scrim. */
type ConfirmChoice = 'confirm' | 'alt' | 'cancel';

/** What `decide` answers: the choice, and whether the user asked to keep it. Never kept on Cancel. */
export interface ConfirmDecision {
  choice: ConfirmChoice;
  remember: boolean;
}

class ConfirmStore {
  current = $state<ConfirmRequest | null>(null);
  typed = $state('');
  /** The `remember` checkbox, unticked on every new request. */
  remember = $state(false);
  #resolve: ((answer: { choice: ConfirmChoice; text: string; remember: boolean }) => void) | null = null;

  ask(request: ConfirmRequest): Promise<boolean> {
    return this.choose(request).then((choice) => choice === 'confirm');
  }

  /** Like `ask`, for a dialog with a second way forward (`altLabel`). */
  choose(request: ConfirmRequest): Promise<ConfirmChoice> {
    return this.#choose(request).then(answer => answer.choice);
  }

  /** Like `choose`, with the `remember` checkbox's state. */
  decide(request: ConfirmRequest & { remember: string }): Promise<ConfirmDecision> {
    return this.#choose(request).then(answer => ({ choice: answer.choice, remember: answer.choice !== 'cancel' && answer.remember }));
  }

  prompt(request: Omit<ConfirmRequest, 'requiredText' | 'altLabel'> & { initialText: string }): Promise<string | null> {
    return this.#choose(request).then(answer => answer.choice === 'confirm' ? answer.text.trim() : null);
  }

  /** A confirm with an optional note: the note trimmed, empty when none was written, or null when cancelled. */
  note(request: Omit<ConfirmRequest, 'requiredText' | 'altLabel' | 'initialText'> & { note: ConfirmNote }): Promise<string | null> {
    return this.#choose(request).then(answer => answer.choice === 'confirm' ? answer.text.trim() : null);
  }

  #choose(request: ConfirmRequest): Promise<{ choice: ConfirmChoice; text: string; remember: boolean }> {
    this.#settle('cancel');
    this.current = request;
    this.typed = request.initialText ?? '';
    this.remember = false;
    return new Promise((resolve) => {
      this.#resolve = resolve;
    });
  }

  answer(value: boolean | ConfirmChoice): void {
    if ((value === true || value === 'confirm') && this.current?.initialText !== undefined && !this.typed.trim()) return;
    if ((value === true || value === 'confirm') && this.current?.note && this.typed.length > this.current.note.max) return;
    if ((value === true || value === 'confirm' || value === 'alt') && this.current?.requiredText !== undefined
      && this.typed !== this.current.requiredText) return;
    this.#settle(value === true ? 'confirm' : value === false ? 'cancel' : value);
  }

  #settle(value: ConfirmChoice): void {
    const resolve = this.#resolve;
    this.#resolve = null;
    this.current = null;
    resolve?.({ choice: value, text: this.typed, remember: this.remember });
  }
}

export const confirm = new ConfirmStore();
