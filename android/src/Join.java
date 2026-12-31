package com.omacus.notebook;

import static com.omacus.notebook.ForegroundSync.*;

import android.os.Handler;
import android.os.Looper;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.Map;
import java.util.Set;
import java.util.concurrent.CompletableFuture;

final class Join {
    enum Step { CODE, REQUESTING, MATCH, PICK, SAVING, RETRY }

    private final Handler ui = new Handler(Looper.getMainLooper());
    private final Runnable check = this::poll;
    private final Notebook notebook;
    private final ForegroundSync sync;
    final Map<String, Book.Page> choices = new LinkedHashMap<>();
    final Set<String> selected = new LinkedHashSet<>();
    Step step = Step.CODE;
    Invitation invite;
    String error;
    boolean approved, visible;
    private boolean polling;
    private int attempt;

    Join(Notebook notebook, ForegroundSync sync) {
        this.notebook = notebook;
        this.sync = sync;
    }

    void request(String code) {
        if (step != Step.CODE) return;
        step = Step.REQUESTING;
        error = null;
        notebook.refresh();
        int ticket = ++attempt;
        sync.request(code.trim(), "Android").whenCompleteAsync((result, failure) -> {
            if (attempt != ticket) {
                sync.cancel(result);
                return;
            }
            if (failure != null) {
                cancel();
                error = SharedPages.status(failure) == OFFLINE
                    ? "Couldn’t connect. Check your connection and try again."
                    : "Check the code on your other device and try again.";
            } else {
                invite = result;
                step = Step.MATCH;
                poll();
            }
            notebook.refresh();
        }, ui::post);
    }

    void poll() {
        ui.removeCallbacks(check);
        if (!visible || !notebook.foreground || step != Step.MATCH || approved || polling) return;
        Invitation current = invite;
        polling = true;
        sync.approved(current).whenCompleteAsync((ready, failure) -> {
            if (current != invite) return;
            polling = false;
            if (failure != null) {
                cancel();
                error = "Couldn’t confirm approval. Get a new code on the other device.";
            } else if (ready) approved = true;
            else ui.postDelayed(check, 2000);
            notebook.refresh();
        }, ui::post);
    }

    void matched() {
        if (step != Step.MATCH || !approved) return;
        step = Step.PICK;
        notebook.state.pages.forEach((id, page) -> {
            if (!Book.Page.QUICK.equals(id)) choices.put(id, page);
        });
        notebook.refresh();
    }

    void confirm() {
        if (step == Step.RETRY) {
            finish(sync.saveConfirmation(invite));
            return;
        }
        if (step != Step.PICK || !approved) return;
        if (!notebook.localSaved()) {
            error = "Finish saving your local pages before joining.";
            notebook.retry();
            notebook.refresh();
            return;
        }
        for (String id : selected) {
            if (!choices.containsKey(id) || !choices.get(id).text.equals(notebook.state.pages.get(id).text)) {
                cancel();
                error = "A page changed. Start again to review it.";
                notebook.refresh();
                return;
            }
        }
        finish(notebook.reviewed().thenComposeAsync(document -> sync.confirm(invite, invite.numbers,
            invite.words, document, new ArrayList<>(selected)), ui::post));
    }

    private void finish(CompletableFuture<Shared> task) {
        step = Step.SAVING;
        error = null;
        notebook.refresh();
        task.whenCompleteAsync((snapshot, failure) -> {
            if (failure == null) {
                notebook.shared.load(snapshot);
                clear();
                if (notebook.foreground) notebook.shared.exchange();
            } else if (SharedPages.status(failure) == PROTECTION) {
                step = Step.RETRY;
                error = "Couldn’t save the link on this device. Keep the app open and try again.";
            } else {
                cancelAfterFailure();
            }
            notebook.refresh();
        }, ui::post);
    }

    private void cancelAfterFailure() {
        sync.cancel(invite);
        clear();
        error = "Couldn’t join. Check your pages on the other device before trying a new code.";
    }

    void cancel() {
        if (step == Step.SAVING || step == Step.RETRY) return;
        sync.cancel(invite);
        clear();
    }

    private void clear() {
        attempt++;
        ui.removeCallbacks(check);
        step = Step.CODE;
        invite = null;
        error = null;
        approved = polling = false;
        choices.clear();
        selected.clear();
    }
}
