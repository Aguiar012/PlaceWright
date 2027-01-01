package dev.placewright.player;

import android.app.Activity;
import android.content.ClipData;
import android.content.ClipDescription;
import android.content.ClipboardManager;
import android.content.Context;
import android.graphics.Rect;
import android.os.Build;
import android.os.PersistableBundle;
import android.view.ActionMode;
import android.view.Menu;
import android.view.MenuItem;
import android.view.View;

/**
 * The system's menu for the box of the game's that is typed in, with what every other box has:
 * Cut, Copy, Paste and Select all. What the player asks for is told to
 * crates/player/src/machine/hand.rs, which does it; so is the same of a keyboard's own menu.
 */
final class EditMenu extends ActionMode.Callback2 {
    private static native void asked(int what);

    private static final int[] ITEMS = {
        android.R.id.selectAll, android.R.id.cut, android.R.id.copy, android.R.id.paste
    };
    private static final int[] WORDS = {
        android.R.string.selectAll, android.R.string.cut, android.R.string.copy,
        android.R.string.paste
    };

    /** The order the system's own boxes have them in. */
    private static final int[] PLACES = {3, 0, 1, 2};

    private static final int GONE = ITEMS.length;

    private final View view;
    private final ClipboardManager clipboard;
    private final Rect caret = new Rect();
    private final boolean[] has = new boolean[ITEMS.length];
    private ActionMode open;

    EditMenu(Activity activity, View view) {
        this.view = view;
        clipboard = (ClipboardManager) activity.getSystemService(Context.CLIPBOARD_SERVICE);
    }

    void show(Rect caret, boolean all, boolean cut, boolean copy, boolean paste) {
        this.caret.set(caret);
        has[0] = all;
        has[1] = cut;
        has[2] = copy;
        // What is on the clipboard is not read for this, and only its kind is asked.
        has[3] = paste && hasText();
        if (!(all || cut || copy || has[3])) {
            hide();
        } else if (open == null) {
            open = view.startActionMode(this, ActionMode.TYPE_FLOATING);
        } else {
            open.invalidate();
            open.invalidateContentRect();
        }
    }

    void hide() {
        ActionMode was = open;
        open = null;
        if (was != null) {
            was.finish();
        }
    }

    /** Tells of what was asked for by its id. Says whether it is one of these. */
    static boolean ask(int id) {
        if (id == android.R.id.pasteAsPlainText) {
            id = android.R.id.paste;
        }
        for (int at = 0; at < ITEMS.length; at++) {
            if (ITEMS[at] == id) {
                asked(at);
                return true;
            }
        }
        return false;
    }

    @Override
    public boolean onCreateActionMode(ActionMode mode, Menu menu) {
        mode.setTitle(null);
        return onPrepareActionMode(mode, menu);
    }

    @Override
    public boolean onPrepareActionMode(ActionMode mode, Menu menu) {
        menu.clear();
        for (int at = 0; at < ITEMS.length; at++) {
            if (has[at]) {
                menu.add(Menu.NONE, ITEMS[at], PLACES[at], WORDS[at])
                        .setShowAsAction(MenuItem.SHOW_AS_ACTION_IF_ROOM);
            }
        }
        return true;
    }

    @Override
    public boolean onActionItemClicked(ActionMode mode, MenuItem item) {
        return ask(item.getItemId());
    }

    @Override
    public void onDestroyActionMode(ActionMode mode) {
        if (open == mode) {
            open = null;
            asked(GONE);
        }
    }

    @Override
    public void onGetContentRect(ActionMode mode, View view, Rect out) {
        out.set(caret);
    }

    private boolean hasText() {
        ClipDescription about = clipboard.getPrimaryClipDescription();
        return about != null
                && (about.hasMimeType(ClipDescription.MIMETYPE_TEXT_PLAIN)
                        || about.hasMimeType(ClipDescription.MIMETYPE_TEXT_HTML));
    }

    /** One that is secret is shown to nobody by the system, and kept in no history. */
    void copy(String text, boolean secret) {
        ClipData clip = ClipData.newPlainText(null, text);
        if (secret) {
            PersistableBundle about = new PersistableBundle();
            about.putBoolean(
                    Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU
                            ? ClipDescription.EXTRA_IS_SENSITIVE
                            : "android.content.extra.IS_SENSITIVE",
                    true);
            clip.getDescription().setExtras(about);
        }
        clipboard.setPrimaryClip(clip);
    }

    String pasted() {
        ClipData clip = clipboard.getPrimaryClip();
        CharSequence text =
                clip == null || clip.getItemCount() == 0 ? null : clip.getItemAt(0).getText();
        return text == null ? null : text.toString();
    }
}
