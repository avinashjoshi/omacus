package com.omacus.notebook;

import android.app.Instrumentation;
import android.os.Bundle;

public final class SignatureTest extends Instrumentation {
    private static native int check();

    @Override public void onCreate(Bundle arguments) {
        start();
    }

    @Override public void onStart() {
        System.loadLibrary("signatures");
        Bundle result = new Bundle();
        result.putInt("signatures", check());
        finish(0, result);
    }
}
