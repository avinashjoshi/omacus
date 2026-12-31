package com.omacus.notebook;

import static com.omacus.notebook.ForegroundSync.*;

import android.os.Handler;
import android.os.Looper;
import java.util.LinkedHashMap;
import java.util.Map;
import java.util.Set;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.ConcurrentHashMap;

final class SharedPages {
    private final Handler ui = new Handler(Looper.getMainLooper());
    private final Runnable submit = this::flush;
    private final Notebook notebook;
    final ForegroundSync sync;
    final Map<String, Book.Page> pages = new LinkedHashMap<>();
    private final Set<String> edited = ConcurrentHashMap.newKeySet();
    private Shared saved;
    private boolean saving, requested, exchanging, exchanged;
    private int exchangeError;
    boolean failed, review, stale;
    String active;
    int generation;

    SharedPages(Notebook notebook, ForegroundSync sync) {
        this.notebook = notebook;
        this.sync = sync;
    }

    static int status(Throwable error) {
        while (error.getCause() != null && !(error instanceof Failure)) error = error.getCause();
        return error instanceof Failure ? ((Failure) error).status : INTERNAL;
    }

    boolean linked() {
        return saved != null;
    }

    void load(Shared snapshot) {
        saved = snapshot;
        if (snapshot == null) return;
        Position p = snapshot.position;
        active = p == null ? null : p.id;
        snapshot.pages.forEach((id, text) -> {
            boolean resume = id.equals(active);
            pages.put(id, new Book.Page(id, text, resume ? p.start : text.length(),
                resume ? p.end : text.length()));
        });
        generation++;
    }

    void select(String id) {
        active = id;
        schedule();
    }

    void edit(Book.Page page, boolean changed) {
        pages.put(page.id, page);
        if (exchanging && changed) edited.add(page.id);
        schedule();
    }

    private void schedule() {
        if (!ui.hasCallbacks(submit)) ui.postDelayed(submit, 50);
    }

    void exchange() {
        if (review || stale || exchanging || !linked()) return;
        requested = true;
        exchangeError = 0;
        flush();
    }

    void retry() {
        failed = false;
        flush();
    }

    private Book.Page draft() {
        for (Book.Page page : pages.values()) {
            if (!page.text.equals(saved.pages.get(page.id))) return page;
        }
        return null;
    }

    void flush() {
        ui.removeCallbacks(submit);
        if (!linked() || saving || exchanging || failed || stale) return;
        Book.Page page = pages.get(active);
        Position position = page == null ? null : new Position(active, page.start, page.end, true);
        Position prev = saved.position;
        Book.Page edit = draft();
        if (edit != null) {
            if (position == null && !notebook.localSaved()) position = prev;
            persist(sync.save(saved, edit.id, edit.text, position));
        } else if (position == null ? prev != null && notebook.localSaved()
                : prev == null || !active.equals(prev.id) || prev.start != page.start || prev.end != page.end) {
            persist(sync.move(saved, position));
        } else if (requested && notebook.foreground) {
            requested = false;
            exchanging = true;
            edited.clear();
            sync.exchange(saved, edited).whenCompleteAsync(this::received, ui::post);
        }
        notebook.refresh();
    }

    void pause() {
        requested = false;
        flush();
    }

    private void persist(CompletableFuture<Shared> operation) {
        saving = true;
        operation.whenCompleteAsync((snapshot, error) -> {
            saving = false;
            if (error == null) {
                saved = snapshot;
                flush();
            } else {
                requested = false;
                stale = status(error) == STALE;
                failed = true;
                notebook.refresh();
            }
        }, ui::post);
    }

    private void received(Shared next, Throwable error) {
        exchanging = false;
        if (error != null) {
            int code = status(error);
            stale = code == STALE;
            review = code == CONFLICT || code == REVIEW || stale;
            exchangeError = code;
        } else {
            for (String id : edited) {
                if (!saved.pages.get(id).equals(next.pages.get(id))) stale = true;
            }
            if (!stale) {
                saved = next;
                exchanged = true;
                next.pages.forEach((id, text) -> {
                    Book.Page old = pages.get(id);
                    if (edited.contains(id) || old != null && old.text.equals(text)) return;
                    pages.put(id, new Book.Page(id, text, old == null ? text.length() : old.start,
                        old == null ? text.length() : old.end));
                    generation++;
                    if (id.equals(active) && notebook.sharing()) notebook.replaceText();
                });
            }
        }
        flush();
        notebook.refresh();
    }

    String status() {
        if (stale) return "Not saved · Review";
        if (failed) return "Not saved";
        if (saving || draft() != null) return "Saving…";
        if (review) return "Needs review";
        if (requested || exchanging) return "Syncing…";
        if (exchangeError == OFFLINE && saved.pending) return "Offline · Pending";
        if (exchangeError != 0) return saved.pending ? "Pending · Sync failed" : "Sync failed";
        if (saved.pending) return "Pending";
        return exchanged ? "Exchanged" : "Saved here";
    }

    String detail() {
        if (stale) return "The saved copy changed. Your edits are still open here. Review both copies before continuing.";
        if (failed) return "Couldn’t save on this device. Keep this app open and try again.";
        if (review) return "Another version or a deletion needs review. Sync has stopped. Check your pages on the other device.";
        if (saving || draft() != null) return "Saving your changes on this device.";
        if (requested || exchanging) return "Exchanging shared pages…";
        if (exchangeError == PROTECTION) return "Couldn’t save the exchange. Your changes are still here. Try again.";
        if (exchangeError != 0) return "Couldn’t exchange pages. Your changes are saved here. Check your connection and try again.";
        if (saved.pending) return "Saved on this device. Sync now to exchange your changes.";
        if (exchanged) return "Exchanged with the server. Other devices may not have received these changes yet.";
        return "Shared pages are saved here. Sync now to check for changes.";
    }

    boolean canExchange() {
        return !requested && !exchanging && !stale && !review && !failed;
    }

    boolean retryExchange() {
        return exchangeError != 0;
    }
}
