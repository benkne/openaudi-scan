package io.github.benkne.openaudiscan;

import android.app.NativeActivity;
import android.content.Context;
import android.os.Build;
import android.os.Bundle;
import android.text.InputType;
import android.view.KeyEvent;
import android.view.View;
import android.view.ViewGroup;
import android.view.inputmethod.BaseInputConnection;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;
import android.view.inputmethod.InputMethodManager;
import android.window.OnBackInvokedDispatcher;

/** Hosts the Rust program and passes on what the on-screen keyboard types. See src/android.rs. */
public class MainActivity extends NativeActivity {
    static {
        System.loadLibrary("openaudi");
    }

    static native void typed(int delete, String text);

    static native void pressed(int keyCode);

    static native void changed();

    private View keyboardTarget;

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        keyboardTarget = new KeyboardTarget(this);
        addContentView(keyboardTarget, new ViewGroup.LayoutParams(1, 1));
        if (Build.VERSION.SDK_INT >= 33) {
            // Back closes a dialog, like Escape. Home leaves the program.
            getOnBackInvokedDispatcher().registerOnBackInvokedCallback(
                    OnBackInvokedDispatcher.PRIORITY_DEFAULT, () -> pressed(KeyEvent.KEYCODE_ESCAPE));
        }
    }

    @Override
    public void onGlobalLayout() {
        super.onGlobalLayout();
        changed();
    }

    @Override
    protected void onDestroy() {
        // The windowing library can start only once per process.
        System.exit(0);
    }

    /** Called from Rust, on its own thread. */
    void showKeyboard(boolean on) {
        runOnUiThread(() -> {
            InputMethodManager imm = (InputMethodManager) getSystemService(Context.INPUT_METHOD_SERVICE);
            if (on) {
                keyboardTarget.requestFocus();
                imm.showSoftInput(keyboardTarget, 0);
            } else {
                imm.hideSoftInputFromWindow(keyboardTarget.getWindowToken(), 0);
                // Or Android opens the keyboard again when the program comes back to the front.
                keyboardTarget.clearFocus();
            }
        });
    }

    /** An invisible view that the keyboard types into. The text itself lives in the Rust program. */
    private static class KeyboardTarget extends View {
        KeyboardTarget(Context context) {
            super(context);
            setFocusable(true);
            setFocusableInTouchMode(true);
        }

        @Override
        public boolean onCheckIsTextEditor() {
            return true;
        }

        @Override
        public InputConnection onCreateInputConnection(EditorInfo info) {
            // Without suggestions, because the keyboard cannot see the text around the cursor.
            info.inputType = InputType.TYPE_CLASS_TEXT
                    | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
                    | InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD;
            info.imeOptions = EditorInfo.IME_ACTION_DONE
                    | EditorInfo.IME_FLAG_NO_EXTRACT_UI
                    | EditorInfo.IME_FLAG_NO_FULLSCREEN;
            return new Connection(this);
        }
    }

    private static class Connection extends BaseInputConnection {
        /** Shown already, but the keyboard may still change it. */
        private String open = "";

        Connection(View view) {
            super(view, false);
        }

        private void replaceOpen(CharSequence text) {
            typed(open.codePointCount(0, open.length()), text.toString());
        }

        @Override
        public boolean commitText(CharSequence text, int cursor) {
            replaceOpen(text);
            open = "";
            return true;
        }

        @Override
        public boolean setComposingText(CharSequence text, int cursor) {
            replaceOpen(text);
            open = text.toString();
            return true;
        }

        @Override
        public boolean finishComposingText() {
            open = "";
            return true;
        }

        @Override
        public boolean deleteSurroundingText(int before, int after) {
            typed(before, "");
            for (int i = 0; i < after; i++) {
                pressed(KeyEvent.KEYCODE_FORWARD_DEL);
            }
            return true;
        }

        @Override
        public boolean deleteSurroundingTextInCodePoints(int before, int after) {
            return deleteSurroundingText(before, after);
        }

        @Override
        public boolean performEditorAction(int action) {
            pressed(KeyEvent.KEYCODE_ENTER);
            return true;
        }

        @Override
        public boolean sendKeyEvent(KeyEvent event) {
            if (event.getAction() == KeyEvent.ACTION_DOWN) {
                int c = event.getUnicodeChar();
                if (c >= ' ') {
                    typed(0, new String(Character.toChars(c)));
                } else {
                    pressed(event.getKeyCode());
                }
            }
            return true;
        }
    }
}
