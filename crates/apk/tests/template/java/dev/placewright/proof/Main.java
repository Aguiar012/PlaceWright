package dev.placewright.proof;

import android.app.Activity;
import android.content.res.AssetFileDescriptor;
import android.os.Bundle;
import android.util.Log;
import android.widget.TextView;
import java.io.BufferedReader;
import java.io.FileInputStream;
import java.io.InputStreamReader;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.channels.FileChannel;
import java.util.ArrayList;
import java.util.List;

/**
 * Finds the pack as the player is to, reads it where it lies, and logs what it found
 * under "ApkProof". The proof's pack holds, at every eighth byte, its own place in the
 * pack, so a wrong place or a wrong order of pieces shows.
 */
public final class Main extends Activity {
    private static native int page();

    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);
        String said;
        try {
            System.loadLibrary("proof");
            said = look();
        } catch (Throwable error) {
            said = "FAILED " + error;
        }
        Log.i("ApkProof", said);
        TextView view = new TextView(this);
        view.setText(said);
        setContentView(view);
        view.postDelayed(this::finishAndRemoveTask, 2000);
    }

    private String look() throws Exception {
        List<String> names = new ArrayList<>();
        List<Long> lengths = new ArrayList<>();
        boolean split = List.of(getAssets().list("")).contains("game.pwpack.pieces");
        if (split) {
            BufferedReader lines = new BufferedReader(
                new InputStreamReader(getAssets().open("game.pwpack.pieces")));
            for (String line; (line = lines.readLine()) != null; ) {
                names.add("game.pwpack." + (names.size() + 1));
                lengths.add(Long.parseLong(line));
            }
        } else {
            names.add("game.pwpack");
        }
        long from = 0;
        StringBuilder starts = new StringBuilder();
        for (int n = 0; n < names.size(); n++) {
            try (AssetFileDescriptor piece = getAssets().openFd(names.get(n));
                 FileInputStream file = new FileInputStream(piece.getFileDescriptor())) {
                long start = piece.getStartOffset();
                long length = piece.getLength();
                if (split && length != lengths.get(n)) {
                    throw new Exception(names.get(n) + " has " + length);
                }
                FileChannel channel = file.getChannel();
                for (long at : new long[] {0, length / 2 / 8 * 8, length - 8}) {
                    ByteBuffer word = ByteBuffer.allocate(8).order(ByteOrder.LITTLE_ENDIAN);
                    channel.read(word, start + at);
                    if (word.getLong(0) != from + at) {
                        throw new Exception("at " + (from + at) + " is " + word.getLong(0));
                    }
                }
                starts.append(' ').append(start % 16384);
                from += length;
            }
        }
        byte[] join = new byte[64];
        int read = getAssets().open("join.toml").read(join);
        return "GOOD " + getPackageName() + ", label " + getTitle() + ", pack " + from + " in "
            + names.size() + ", past a page" + starts + ", page " + page() + ", join "
            + new String(join, 0, read).trim();
    }
}
