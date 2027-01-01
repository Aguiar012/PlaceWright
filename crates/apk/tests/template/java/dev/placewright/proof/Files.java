package dev.placewright.proof;

import android.content.ContentProvider;
import android.content.ContentValues;
import android.database.Cursor;
import android.net.Uri;

/** A provider of nothing: Android refuses an app whose authority another has. */
public final class Files extends ContentProvider {
    @Override public boolean onCreate() { return true; }
    @Override public String getType(Uri uri) { return null; }
    @Override public Uri insert(Uri uri, ContentValues values) { return null; }
    @Override public int delete(Uri uri, String where, String[] of) { return 0; }
    @Override public int update(Uri uri, ContentValues values, String where, String[] of) {
        return 0;
    }
    @Override public Cursor query(Uri uri, String[] what, String where, String[] of, String by) {
        return null;
    }
}
