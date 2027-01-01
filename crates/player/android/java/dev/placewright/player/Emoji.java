package dev.placewright.player;

import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Paint;

/**
 * Emoji as the phone has them, drawn by the system with its own font, for
 * crates/player/src/machine/emoji.rs. The font is not ours to pass on, and none is in the app.
 */
final class Emoji {
    /** How much of the square is above the baseline, as `emoji_square` in crates/text has it. */
    private static final float ABOVE = 0.97f / 1.25f;

    private Emoji() {}

    static boolean has(String emoji) {
        return new Paint().hasGlyph(emoji);
    }

    /** The colours of a square, `side` pixels a side, with the emoji across it. */
    static int[] draw(String emoji, int side) {
        Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG | Paint.FILTER_BITMAP_FLAG);
        paint.setTextSize(side);
        // As wide as the square.
        paint.setTextSize(Math.min(side * side / Math.max(paint.measureText(emoji), 1), side));
        float left = (side - paint.measureText(emoji)) / 2;
        Bitmap bitmap = Bitmap.createBitmap(side, side, Bitmap.Config.ARGB_8888);
        new Canvas(bitmap).drawText(emoji, left, side * ABOVE, paint);
        int[] colours = new int[side * side];
        bitmap.getPixels(colours, 0, side, 0, 0, side, side);
        bitmap.recycle();
        return colours;
    }
}
