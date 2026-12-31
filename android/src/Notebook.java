package com.omacus.notebook;

import android.content.Context;
import android.os.Handler;
import android.os.Looper;
import java.io.IOException;
import java.util.concurrent.Executor;
import java.util.concurrent.Executors;
import org.json.JSONException;

final class Notebook {
    private static Notebook instance;

    static Notebook get(Context context) {
        if (instance == null) instance = new Notebook(new Book(context.getNoBackupFilesDir()));
        return instance;
    }

    private final Handler ui = new Handler(Looper.getMainLooper());
    private final Executor worker = Executors.newSingleThreadExecutor();
    private final Book book;
    private final Runnable submit = this::flush;
    private Runnable listener;
    private long revision;
    private boolean dirty, working, pendingQuick;
    private long evaluated = -1;
    private String[] result;

    Book.State state;
    String[] lines;
    boolean failed;

    private Notebook(Book book) {
        this.book = book;
        load();
    }

    void attach(Runnable view) {
        listener = view;
        refresh();
    }

    void detach(Runnable view) {
        if (listener == view) listener = null;
    }

    private void refresh() {
        if (listener != null) listener.run();
    }

    private void load() {
        failed = false;
        refresh();
        worker.execute(() -> {
            try {
                Book.State loaded = book.load();
                ui.post(() -> {
                    state = loaded;
                    if (pendingQuick) openQuick();
                    else changed(true);
                });
            } catch (IOException | JSONException error) {
                ui.post(() -> {
                    failed = true;
                    refresh();
                });
            }
        });
    }

    Book.Page current() {
        return state.pages.get(state.active);
    }

    void switchTo(String id) {
        if (state.active.equals(id)) return;
        state.returnTo = null;
        if (id == null) state.add();
        else state.active = id;
        changed(true);
    }

    void openQuick() {
        pendingQuick = state == null;
        if (pendingQuick) return;
        state.openQuick();
        changed(true);
    }

    void edit(String text, int start, int end) {
        Book.Page old = current();
        boolean edited = !text.equals(old.text);
        if (!edited && start == old.start && end == old.end) return;
        state.pages.put(old.id, new Book.Page(old.id, text, start, end));
        changed(edited);
    }

    private void changed(boolean recalculate) {
        if (recalculate) {
            revision++;
            lines = null;
        }
        if (!dirty) ui.postDelayed(submit, 50);
        dirty = true;
        refresh();
    }

    void retry() {
        if (state == null) load();
        else {
            dirty = true;
            flush();
        }
    }

    void flush() {
        if (!dirty || working) return;
        ui.removeCallbacks(submit);
        dirty = false;
        working = true;
        Book.State snapshot = new Book.State(state);
        long request = revision;
        worker.execute(() -> {
            try {
                if (evaluated != request) {
                    result = book.evaluate(snapshot, request);
                    evaluated = request;
                }
                String[] ready = result;
                ui.post(() -> {
                    if (request == revision && snapshot.active.equals(state.active)) {
                        lines = ready;
                        refresh();
                    }
                });
                book.persist(snapshot);
                ui.post(() -> finished(false));
            } catch (IOException | JSONException error) {
                ui.post(() -> finished(true));
            }
        });
    }

    private void finished(boolean error) {
        working = false;
        failed = error;
        refresh();
        flush();
    }
}
