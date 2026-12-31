package dev.mtsu.boite.window;

import android.text.Editable;
import android.text.InputType;
import android.text.Selection;
import android.text.TextUtils;
import android.view.KeyEvent;
import android.view.View;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.view.inputmethod.BaseInputConnection;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.ExtractedText;
import android.view.inputmethod.ExtractedTextRequest;
import android.view.inputmethod.InputConnection;
import android.view.inputmethod.InputMethodManager;
import android.view.inputmethod.TextAttribute;

/**
 * What the keyboard writes in. It shows nothing: it has the text of the field that the window draws, so that the
 * keyboard sees the words around the caret, and tells the window each time that the keyboard changed it.
 */
final class Keys extends View {
    /** What a field is, as {@code src/android/keys.rs} says it. */
    private static final int NONE = 0;
    private static final int LINES = 2;
    private static final int SECRET = 3;
    private static final int SHELL = 4;

    private final Main main;
    private final InputMethodManager keyboard;
    private final Editable text = Editable.Factory.getInstance().newEditable("");
    private int kind = NONE;
    /** Which text of the window this one began with: what the keyboard did to an older one is worth nothing. */
    private int serial;
    private Wire wire;
    /** Between two fields there is a frame that has none, for which the keyboard does not go. */
    private final Runnable hides = this::hides;

    Keys(Main main) {
        super(main);
        this.main = main;
        keyboard = main.getSystemService(InputMethodManager.class);
        setFocusable(true);
        setFocusableInTouchMode(true);
        setDefaultFocusHighlightEnabled(false);
        setImportantForAutofill(IMPORTANT_FOR_AUTOFILL_NO);
        setImportantForAccessibility(IMPORTANT_FOR_ACCESSIBILITY_NO);
    }

    /** {@code heard} is the text that the window heard of last, when it is the same field. */
    void field(int kind, String now, String heard, int from, int to, int serial) {
        int had = this.kind;
        String typed = text.toString();
        // The keyboard went on meanwhile: the window hears of it once more, with what it changed itself.
        if (heard != null && !typed.equals(heard)) {
            boolean same = now.equals(heard);
            String both = same ? typed : Main.both(heard, now, typed);
            now = both == null ? typed : both;
            from = same ? Selection.getSelectionStart(text) : now.length();
            to = same ? Selection.getSelectionEnd(text) : now.length();
        }
        this.kind = kind;
        this.serial = serial;
        if (kind == NONE) {
            if (had != NONE) {
                postDelayed(hides, 100);
            }
            // It may be a secret.
            text.clear();
            return;
        }
        removeCallbacks(hides);
        boolean same = TextUtils.equals(text, now);
        BaseInputConnection.removeComposingSpans(text);
        if (!same) {
            text.replace(0, text.length(), now);
        }
        int most = text.length();
        Selection.setSelection(text, Math.min(from, most), Math.min(to, most));
        if (had == NONE) {
            requestFocus();
        }
        if (had != kind || !same) {
            keyboard.restartInput(this);
        } else {
            keyboard.updateSelection(this, from, to, -1, -1);
        }
        WindowInsetsController bars = main.getWindow().getInsetsController();
        if (had == NONE && bars != null) {
            bars.show(WindowInsets.Type.ime());
        }
        if (heard != null && kind != SHELL) {
            // The keys that were pressed before this wait for it, also when nothing was written.
            Main.written(now, from, to, -1, -1, serial);
        }
    }

    private void hides() {
        WindowInsetsController bars = main.getWindow().getInsetsController();
        if (bars != null) {
            bars.hide(WindowInsets.Type.ime());
        }
    }

    @Override
    public boolean onCheckIsTextEditor() {
        return kind != NONE;
    }

    @Override
    public InputConnection onCreateInputConnection(EditorInfo asked) {
        if (kind == NONE) {
            return null;
        }
        asked.imeOptions = EditorInfo.IME_FLAG_NO_EXTRACT_UI | EditorInfo.IME_FLAG_NO_FULLSCREEN;
        asked.inputType = InputType.TYPE_CLASS_TEXT;
        if (kind == SECRET) {
            asked.inputType |= InputType.TYPE_TEXT_VARIATION_PASSWORD;
            asked.imeOptions |= EditorInfo.IME_ACTION_DONE | EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING;
        } else if (kind == SHELL) {
            // The keyboards that would write whole words give each letter at once to such a field.
            asked.inputType |= InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS;
            asked.imeOptions |= EditorInfo.IME_ACTION_NONE | EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING;
        } else {
            asked.inputType |= InputType.TYPE_TEXT_FLAG_AUTO_CORRECT;
            if (kind == LINES) {
                asked.inputType |= InputType.TYPE_TEXT_FLAG_MULTI_LINE | InputType.TYPE_TEXT_FLAG_CAP_SENTENCES;
            } else {
                asked.imeOptions |= EditorInfo.IME_ACTION_DONE;
            }
        }
        asked.initialSelStart = Selection.getSelectionStart(text);
        asked.initialSelEnd = Selection.getSelectionEnd(text);
        asked.setInitialSurroundingText(text);
        wire = new Wire();
        return wire;
    }

    private final class Wire extends BaseInputConnection {
        /** How many changes the keyboard began to give as one. */
        private int within;
        private boolean changed;
        private ExtractedTextRequest follows;

        Wire() {
            super(Keys.this, true);
        }

        @Override
        public Editable getEditable() {
            return text;
        }

        private boolean did(boolean well) {
            changed = true;
            if (within == 0) {
                tells();
            }
            return well;
        }

        private void tells() {
            changed = false;
            if (wire != this || kind == NONE) {
                return;
            }
            int from = Selection.getSelectionStart(text);
            int to = Selection.getSelectionEnd(text);
            int began = getComposingSpanStart(text);
            if (kind == SHELL) {
                if (began < 0 && text.length() > 0) {
                    Main.typed(text.toString(), serial);
                    text.clear();
                    keyboard.updateSelection(Keys.this, 0, 0, -1, -1);
                }
                return;
            }
            int ended = getComposingSpanEnd(text);
            keyboard.updateSelection(Keys.this, from, to, began, ended);
            if (follows != null) {
                keyboard.updateExtractedText(Keys.this, follows.token, extracted());
            }
            Main.written(text.toString(), from, to, began, ended, serial);
        }

        /** What was written within a change that goes on comes before what is pressed or pasted in it. */
        private void tellsFirst() {
            if (changed) {
                tells();
            }
        }

        private void presses(int code) {
            tellsFirst();
            Main.pressed(code, serial);
        }

        @Override
        public boolean beginBatchEdit() {
            within++;
            return true;
        }

        @Override
        public boolean endBatchEdit() {
            if (within > 0 && --within == 0 && changed) {
                tells();
            }
            return within > 0;
        }

        @Override
        public boolean commitText(CharSequence given, int caret) {
            if (kind != LINES && TextUtils.equals(given, "\n")) {
                return performEditorAction(EditorInfo.IME_ACTION_DONE);
            }
            return did(super.commitText(fits(given), caret));
        }

        /** What is copied may have several lines, which a field of one has no room for. */
        private CharSequence fits(CharSequence given) {
            boolean isOne = kind != LINES && kind != SHELL;
            return isOne && given != null ? given.toString().replaceAll("[\\r\\n]+", " ") : given;
        }

        /** What some keyboards correct a word with, from Android 14 on. */
        @Override
        public boolean replaceText(int from, int to, CharSequence given, int caret, TextAttribute about) {
            return did(super.replaceText(from, to, fits(given), caret, about));
        }

        @Override
        public boolean setComposingText(CharSequence given, int caret) {
            return did(super.setComposingText(fits(given), caret));
        }

        @Override
        public boolean setComposingRegion(int from, int to) {
            // The window may have more of a secret than its points, which the keyboard would write over it.
            return kind == SECRET || did(super.setComposingRegion(from, to));
        }

        @Override
        public boolean finishComposingText() {
            return did(super.finishComposingText());
        }

        @Override
        public boolean deleteSurroundingText(int before, int after) {
            if (erases(before, after)) {
                return true;
            }
            return did(super.deleteSurroundingText(before, after));
        }

        @Override
        public boolean deleteSurroundingTextInCodePoints(int before, int after) {
            if (erases(before, after)) {
                return true;
            }
            return did(super.deleteSurroundingTextInCodePoints(before, after));
        }

        /** What is around the caret of a shell is of its program, which hears the key. */
        private boolean erases(int before, int after) {
            if (kind != SHELL || text.length() > 0) {
                return false;
            }
            for (int at = 0; at < before; at++) {
                presses(KeyEvent.KEYCODE_DEL);
            }
            for (int at = 0; at < after; at++) {
                presses(KeyEvent.KEYCODE_FORWARD_DEL);
            }
            return true;
        }

        @Override
        public boolean setSelection(int from, int to) {
            return did(super.setSelection(from, to));
        }

        @Override
        public boolean performEditorAction(int action) {
            finishComposingText();
            presses(KeyEvent.KEYCODE_ENTER);
            return true;
        }

        @Override
        public boolean performContextMenuAction(int asked) {
            int from = Math.min(Selection.getSelectionStart(text), Selection.getSelectionEnd(text));
            int to = Math.max(Selection.getSelectionStart(text), Selection.getSelectionEnd(text));
            if (asked == android.R.id.selectAll) {
                return setSelection(0, text.length());
            } else if (asked == android.R.id.paste || asked == android.R.id.pasteAsPlainText) {
                // What is pasted comes after the word, and not in its place.
                finishComposingText();
                tellsFirst();
                Main.pasted(main.clip(), serial);
                return true;
            } else if ((asked == android.R.id.copy || asked == android.R.id.cut) && from < to && kind != SECRET) {
                main.clips(text.subSequence(from, to).toString());
                // A word that is being written would go in the place of what is selected.
                return asked == android.R.id.copy || finishComposingText() && commitText("", 1);
            }
            return false;
        }

        /** Some keyboards press a key rather than say what it does. */
        @Override
        public boolean sendKeyEvent(KeyEvent event) {
            if (event.getAction() != KeyEvent.ACTION_DOWN) {
                return true;
            }
            // What the key writes comes after the word, and not in its place.
            finishComposingText();
            int from = Selection.getSelectionStart(text);
            int to = Selection.getSelectionEnd(text);
            int letter = event.getUnicodeChar();
            switch (event.getKeyCode()) {
                case KeyEvent.KEYCODE_ENTER:
                case KeyEvent.KEYCODE_NUMPAD_ENTER:
                    return commitText("\n", 1);
                case KeyEvent.KEYCODE_DEL:
                    if (from != to) {
                        return commitText("", 1);
                    } else if (from > 0) {
                        return deleteSurroundingTextInCodePoints(1, 0);
                    }
                    break;
                case KeyEvent.KEYCODE_FORWARD_DEL:
                    return from == to ? deleteSurroundingTextInCodePoints(0, 1) : commitText("", 1);
                case KeyEvent.KEYCODE_TAB:
                    break;
                default:
                    // An accent that waits for its letter is less than nothing.
                    if (letter > 0 && !event.isCtrlPressed()) {
                        return commitText(new String(Character.toChars(letter)), 1);
                    }
            }
            presses(event.getKeyCode());
            return true;
        }

        private ExtractedText extracted() {
            ExtractedText all = new ExtractedText();
            all.text = text.toString();
            all.partialStartOffset = -1;
            all.partialEndOffset = -1;
            all.selectionStart = Selection.getSelectionStart(text);
            all.selectionEnd = Selection.getSelectionEnd(text);
            all.flags = kind == LINES ? 0 : ExtractedText.FLAG_SINGLE_LINE;
            return all;
        }

        @Override
        public ExtractedText getExtractedText(ExtractedTextRequest asked, int flags) {
            if ((flags & GET_EXTRACTED_TEXT_MONITOR) != 0) {
                follows = asked;
            }
            return extracted();
        }
    }
}
