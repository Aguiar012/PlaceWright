package com.google.androidgamesdk;

import android.view.inputmethod.EditorInfo;
import com.google.androidgamesdk.gametextinput.InputConnection;
import com.google.androidgamesdk.gametextinput.Settings;
import java.util.function.IntPredicate;

/**
 * The view the game is drawn on, whose keyboard may also ask for what is in its own menu, such
 * as to paste. `GameActivity`'s own hears nothing of that and lets only its package give it
 * another connection to the keyboard, so this is in there.
 */
public final class TypingView extends GameActivity.InputEnabledSurfaceView {
    /** `menu` is given the id of what the keyboard asks for, and says whether it does it. */
    public TypingView(GameActivity activity, IntPredicate menu) {
        activity.super(activity);
        EditorInfo about = activity.getImeEditorInfo();
        mInputConnection =
                new InputConnection(
                        activity, this, new Settings(about, about.inputType == 0)) {
                    @Override
                    public boolean performContextMenuAction(int id) {
                        return menu.test(id) || super.performContextMenuAction(id);
                    }
                };
        mInputConnection.setListener(activity);
    }
}
