package com.omacus.notebook;

import static java.nio.charset.StandardCharsets.UTF_8;

import java.io.File;
import java.util.List;
import java.util.Set;
import java.util.concurrent.CompletableFuture;
import org.json.JSONException;
import org.json.JSONObject;

public final class SharedTestActivity extends NotebookActivity {
    private static Notebook fixture;

    @Override Notebook openNotebook() {
        if (fixture == null) {
            File directory = getNoBackupFilesDir();
            Book book = new Book(directory);
            if (!new File(directory, "notebook").exists()) {
                Book.State state = new Book.State();
                state.active = "ferry";
                add(state, "ferry", "Ferry\n5 × 6");
                add(state, "private_note", "Ferry\n9 × 7");
                add(state, Book.Page.QUICK, "Scratch\n7 + 3");
                try {
                    book.evaluate(state, 1);
                    book.persist(state);
                } catch (Exception error) {
                    throw new AssertionError();
                }
            }
            fixture = new Notebook(new Book(directory), new Client(directory));
        }
        return fixture;
    }

    private static void add(Book.State state, String id, String text) {
        state.pages.put(id, new Book.Page(id, text, text.length(), text.length()));
    }

    private static final class Client extends ForegroundSync {
        private final SyncRelay control = new SyncRelay(33541);
        private final File hold;
        private Invitation real;

        Client(File directory) {
            super(new SyncStore(directory), new SyncRelay(33542));
            hold = new File(directory, "hold");
        }

        private JSONObject desktop(String action) {
            byte[] reply = control.send("GET".getBytes(UTF_8), ("/v1/" + action).getBytes(UTF_8),
                "[]".getBytes(UTF_8), new byte[0]);
            if (reply == null || reply[0] != 0 || (reply[1] & 255) != 200) throw new AssertionError();
            try {
                return new JSONObject(new String(reply, 2, reply.length - 2, UTF_8));
            } catch (JSONException invalid) {
                throw new AssertionError();
            }
        }

        @Override CompletableFuture<Invitation> request(String code, String name) {
            if (!code.equals("EXAMPLE")) throw new AssertionError();
            return CompletableFuture.supplyAsync(() -> desktop("start").optString("code"))
                .thenCompose(value -> super.request(value, name))
                .thenApplyAsync(actual -> {
                    real = actual;
                    JSONObject expected = desktop("match");
                    if (!real.numbers.equals(expected.optString("numbers"))
                            || !real.words.equals(expected.optString("words"))) throw new AssertionError();
                    try {
                        return new Invitation(new JSONObject().put("numbers", "000 000")
                            .put("words", "sample words for testing"));
                    } catch (JSONException invalid) {
                        throw new AssertionError();
                    }
                });
        }

        @Override CompletableFuture<Boolean> approved(Invitation expected) {
            return super.approved(real);
        }

        @Override CompletableFuture<Shared> confirm(Invitation expected, String numbers, String words,
                                                    byte[] offline, List<String> selected) {
            if (!numbers.equals("000 000") || !words.equals("sample words for testing")) throw new AssertionError();
            return super.confirm(real, real.numbers, real.words, offline, selected);
        }

        @Override CompletableFuture<Shared> saveConfirmation(Invitation expected) {
            return super.saveConfirmation(real);
        }

        @Override CompletableFuture<Void> cancel(Invitation expected) {
            return super.cancel(real);
        }

        @Override CompletableFuture<Shared> exchange(Shared expected, Set<String> edited) {
            return super.exchange(expected, edited).thenApplyAsync(incoming -> {
                long until = android.os.SystemClock.elapsedRealtime() + 90000;
                while (hold.exists()) {
                    if (android.os.SystemClock.elapsedRealtime() > until) throw new AssertionError();
                    android.os.SystemClock.sleep(50);
                }
                return incoming;
            });
        }
    }
}
