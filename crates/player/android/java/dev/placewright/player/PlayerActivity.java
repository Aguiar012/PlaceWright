package dev.placewright.player;

import android.os.Process;
import com.google.androidgamesdk.GameActivity;

/** The game's only screen. It loads the player's library, which does the rest. */
public final class PlayerActivity extends GameActivity {
    /**
     * Ends the process with the game, which has closed by now: the library can be started
     * once in each.
     */
    @Override
    protected void onDestroy() {
        super.onDestroy();
        Process.killProcess(Process.myPid());
    }
}
