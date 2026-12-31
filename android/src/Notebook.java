package com.omacus.notebook;

import android.content.Context;
import android.os.Handler;
import android.os.Looper;
import java.io.IOException;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.Executor;
import java.util.concurrent.Executors;
import org.json.JSONException;

final class Notebook {
    private static Notebook instance;

    static Notebook get(Context context) {
        if (instance == null) instance = new Notebook(new Book(context.getNoBackupFilesDir()), ForegroundSync.get(context));
        return instance;
    }

    private final Handler ui = new Handler(Looper.getMainLooper());
    private final Executor worker = Executors.newSingleThreadExecutor();
    private final Book book;
    private final Book.Calculator calculator = new Book.Calculator();
    final SharedPages shared;
    final Join join;
    private final Runnable submit = this::flush;
    private Runnable listener;
    private long revision;
    private boolean dirty, localDirty, working, pendingQuick;
    private long evaluated = -1;
    private Book.Answers result;

    Book.State state;
    Book.Answers lines;
    boolean failed, foreground, protectedError, missing, localOnly;
    int replacement;

    Notebook(Book book, ForegroundSync sync) {
        this.book = book;
        shared = new SharedPages(this, sync);
        join = new Join(this, sync);
        load();
    }

    void attach(Runnable view) {
        listener = view;
        refresh();
    }

    void detach(Runnable view) {
        if (listener == view) listener = null;
    }

    void refresh() {
        if (listener != null) listener.run();
    }

    private void load() {
        failed = false;
        protectedError = missing = false;
        refresh();
        worker.execute(() -> {
            try {
                Book.State loaded = book.load();
                shared.sync.open().whenCompleteAsync((snapshot, error) -> {
                    state = loaded;
                    protectedError = error != null;
                    if (!protectedError) {
                        shared.load(snapshot);
                        missing = shared.active != null && !shared.pages.containsKey(shared.active);
                    }
                    if (ready()) resume();
                    else refresh();
                }, ui::post);
            } catch (IOException | JSONException error) {
                ui.post(() -> {
                    failed = true;
                    refresh();
                });
            }
        });
    }

    boolean ready() {
        return state != null && !protectedError && !missing;
    }

    void openLocal() {
        localOnly = protectedError;
        protectedError = missing = false;
        shared.select(null);
        resume();
    }

    private void resume() {
        if (pendingQuick) openQuick();
        else changed(true);
    }

    boolean sharing() {
        return shared.active != null && state.returnTo == null;
    }

    Book.Page current() {
        return sharing() ? shared.pages.get(shared.active) : state.pages.get(state.active);
    }

    void switchTo(String id, boolean remote) {
        if (sharing() == remote && current().id.equals(id)) return;
        if (state.returnTo != null) state.active = state.returnTo;
        state.returnTo = null;
        if (remote) shared.select(id);
        else {
            if (id == null) state.add();
            else state.active = id;
            shared.select(null);
        }
        changed(true);
    }

    void openQuick() {
        pendingQuick = !ready();
        if (pendingQuick) return;
        if (sharing()) state.returnTo = state.active;
        state.openQuick();
        changed(true);
    }

    void edit(String text, int start, int end) {
        Book.Page old = current();
        boolean edited = !text.equals(old.text);
        if (!edited && start == old.start && end == old.end) return;
        Book.Page page = new Book.Page(old.id, text, start, end);
        if (sharing()) shared.edit(page, edited);
        else state.pages.put(old.id, page);
        changed(edited);
    }

    void replaceText() {
        replacement++;
        changed(true);
    }

    private void changed(boolean recalculate) {
        if (!sharing()) localDirty = true;
        if (recalculate) {
            revision++;
            lines = null;
        }
        if (!dirty) ui.postDelayed(submit, 50);
        dirty = true;
        refresh();
    }

    void retry() {
        if (!ready()) {
            state = null;
            load();
        }
        else {
            localDirty = dirty = true;
            flush();
        }
    }

    boolean localSaved() {
        return !localDirty && !working && !failed;
    }

    CompletableFuture<byte[]> reviewed() {
        flush();
        CompletableFuture<byte[]> document = new CompletableFuture<>();
        worker.execute(() -> {
            try {
                document.complete(book.savedDocument());
            } catch (IOException failure) {
                document.completeExceptionally(failure);
            }
        });
        return document;
    }

    void flush() {
        if (!dirty || working) return;
        ui.removeCallbacks(submit);
        dirty = false;
        working = true;
        boolean persist = localDirty;
        localDirty = false;
        Book.Page remote = sharing() ? current() : null;
        Book.State snapshot = new Book.State(state);
        long request = revision;
        worker.execute(() -> {
            try {
                if (persist && remote != null) book.evaluate(snapshot, request);
                if (evaluated != request || persist && remote == null) {
                    result = remote == null ? book.evaluate(snapshot, request)
                        : calculator.evaluate(remote.text, request);
                    evaluated = request;
                }
                Book.Answers ready = result;
                ui.post(() -> {
                    if (request == revision && snapshot.active.equals(state.active)) {
                        lines = ready;
                        refresh();
                    }
                });
                if (persist) book.persist(snapshot);
                ui.post(() -> finished(false));
            } catch (IOException | JSONException error) {
                ui.post(() -> finished(true));
            }
        });
    }

    private void finished(boolean error) {
        working = false;
        failed = error;
        if (error) localDirty = true;
        refresh();
        flush();
        shared.flush();
    }
}
