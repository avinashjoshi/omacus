package com.omacus.notebook;

import static java.nio.charset.StandardCharsets.UTF_8;

import android.content.Context;
import java.io.IOException;
import java.nio.ByteBuffer;
import java.security.GeneralSecurityException;
import java.security.ProviderException;
import java.util.Arrays;
import java.util.Collections;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.Executor;
import java.util.concurrent.Executors;
import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

class ForegroundSync {
    static {
        System.loadLibrary("notebook");
    }

    private static native long pair(SyncRelay relay, byte[] code, byte[] name);
    private static native byte[] match(long pair);
    private static native int poll(long pair, SyncRelay relay);
    private static native long join(long pair, SyncRelay relay, byte[] numbers, byte[] words,
                                    byte[] offline, byte[] selected);
    private static native void dropPair(long pair);
    private static native long restore(byte[] plain);
    private static native byte[] checkpoint(long session);
    private static native byte[] snapshot(long session);
    private static native int edit(long session, byte[] id, byte[] text);
    private static native int sync(long session, SyncRelay relay);
    private static native void close(long session);

    static final int INVALID = 1, INTERNAL = 5, OFFLINE = 10, WAITING = 11, MISMATCH = 12,
        REJECTED = 13, STALE = 14, CONFLICT = 15, REVIEW = 16, HTTP = 17, PROTECTION = 18;

    static final class Failure extends RuntimeException {
        final int status;

        Failure(int status) {
            this.status = status;
        }
    }

    private static void check(int status) {
        if (status != 0) throw new Failure(status);
    }

    private static JSONObject json(byte[] bytes) throws JSONException {
        if (bytes == null) throw new Failure(INTERNAL);
        return new JSONObject(new String(bytes, UTF_8));
    }

    static final class Invitation {
        final String numbers, words;

        Invitation(JSONObject comparison) throws JSONException {
            numbers = comparison.getString("numbers");
            words = comparison.getString("words");
        }
    }

    static final class Position {
        final String id;
        final int start, end;
        final boolean editing;

        Position(String id, int start, int end, boolean editing) {
            this.id = id;
            this.start = start;
            this.end = end;
            this.editing = editing;
        }
    }

    static final class Shared {
        final Map<String, String> pages;
        final boolean pending;
        final Position position;

        private Shared(JSONObject snapshot, Position position) throws JSONException {
            Map<String, String> text = new LinkedHashMap<>();
            JSONArray rows = snapshot.getJSONArray("pages");
            for (int i = 0; i < rows.length(); i++) {
                JSONObject page = rows.getJSONObject(i);
                text.put(page.getString("id"), page.getString("text"));
            }
            pages = Collections.unmodifiableMap(text);
            pending = snapshot.getBoolean("pending");
            this.position = position;
        }
    }

    private interface Operation<T> {
        T run() throws IOException, GeneralSecurityException, JSONException;
    }

    private static final Executor worker = Executors.newSingleThreadExecutor(
        task -> new Thread(null, task, "Omacus Sync", 8 * 1024 * 1024));
    private static ForegroundSync instance;

    static synchronized ForegroundSync get(Context context) {
        if (instance == null) {
            instance = new ForegroundSync(new SyncStore(context.getNoBackupFilesDir()), new SyncRelay());
        }
        return instance;
    }

    private final SyncStore store;
    private final SyncRelay relay;
    private long pairing, unsaved;
    private Invitation invitation;
    private Shared current;
    private byte[] sealed;

    ForegroundSync(SyncStore store, SyncRelay relay) {
        this.store = store;
        this.relay = relay;
    }

    private <T> CompletableFuture<T> submit(Operation<T> operation) {
        return CompletableFuture.supplyAsync(() -> {
            try {
                return operation.run();
            } catch (IOException | GeneralSecurityException | ProviderException error) {
                throw new Failure(PROTECTION);
            } catch (JSONException error) {
                throw new Failure(INVALID);
            } catch (Failure error) {
                if (error.status == INTERNAL) discard();
                throw error;
            }
        }, worker);
    }

    CompletableFuture<Invitation> request(String code, String name) {
        return submit(() -> {
            if (pairing != 0 || sealed != null || store.read() != null) throw new Failure(STALE);
            pairing = pair(relay, code.getBytes(UTF_8), name.getBytes(UTF_8));
            try {
                invitation = new Invitation(json(match(pairing)));
                return invitation;
            } finally {
                if (invitation == null) discard();
            }
        });
    }

    private void discard() {
        dropPair(pairing);
        close(unsaved);
        pairing = unsaved = 0;
        invitation = null;
    }

    CompletableFuture<Void> cancel(Invitation expected) {
        return submit(() -> {
            if (expected != null && expected == invitation) discard();
            return null;
        });
    }

    CompletableFuture<Boolean> approved(Invitation expected) {
        return submit(() -> {
            if (expected == null || expected != invitation || unsaved != 0) throw new Failure(STALE);
            int status = poll(pairing, relay);
            if (status == WAITING) return false;
            check(status);
            return true;
        });
    }

    CompletableFuture<Shared> confirm(Invitation expected, String numbers, String words,
                                      byte[] offline, List<String> selected) {
        byte[] reviewed = offline.clone();
        JSONArray ids = new JSONArray(selected);
        return submit(() -> {
            if (expected == null || expected != invitation || unsaved != 0 || store.read() != null)
                throw new Failure(STALE);
            for (int i = 0; i < ids.length(); i++) {
                if ("local-quick-calculation".equals(ids.getString(i))) throw new Failure(INVALID);
            }
            unsaved = join(pairing, relay, numbers.getBytes(UTF_8), words.getBytes(UTF_8),
                reviewed, ids.toString().getBytes(UTF_8));
            return finish(expected);
        });
    }

    CompletableFuture<Shared> saveConfirmation(Invitation expected) {
        return submit(() -> finish(expected));
    }

    private Shared finish(Invitation expected) throws IOException, GeneralSecurityException, JSONException {
        if (expected != invitation || unsaved == 0) throw new Failure(STALE);
        Shared joined = commit(unsaved, null, null);
        discard();
        return joined;
    }

    private Shared commit(long session, Position position, byte[] original)
            throws IOException, GeneralSecurityException, JSONException {
        Shared next = new Shared(json(snapshot(session)), position);
        byte[] location = position == null ? new byte[0] : new JSONArray()
            .put(position.id).put(position.start).put(position.end).put(position.editing)
            .toString().getBytes(UTF_8);
        byte[] data = original == null ? checkpoint(session) : original;
        if (data == null) throw new Failure(INTERNAL);
        byte[] record = ByteBuffer.allocate(4 + location.length + data.length)
            .putInt(location.length).put(location).put(data).array();
        try {
            sealed = store.save(record, sealed);
            current = next;
            return next;
        } finally {
            Arrays.fill(record, (byte) 0);
            Arrays.fill(data, (byte) 0);
        }
    }

    CompletableFuture<Shared> open() {
        return submit(() -> {
            byte[] bytes = store.read();
            if (bytes == null) {
                if (sealed != null) throw new Failure(PROTECTION);
                return null;
            }
            return read(bytes, (session, data, position) -> {
                Shared result = new Shared(json(snapshot(session)), position);
                sealed = bytes;
                current = result;
                return result;
            });
        });
    }

    private interface Action {
        Shared run(long session, byte[] data, Position position)
            throws IOException, GeneralSecurityException, JSONException;
    }

    private Shared read(byte[] bytes, Action action) throws IOException, GeneralSecurityException, JSONException {
        byte[] record = store.open(bytes);
        try {
            ByteBuffer input = ByteBuffer.wrap(record);
            if (input.remaining() < 4) throw new Failure(PROTECTION);
            int size = input.getInt();
            if (size < 0 || size >= input.remaining()) throw new Failure(PROTECTION);
            Position position = null;
            if (size != 0) {
                JSONArray row = new JSONArray(new String(record, 4, size, UTF_8));
                position = new Position(row.getString(0), row.getInt(1), row.getInt(2), row.getBoolean(3));
            }
            byte[] data = Arrays.copyOfRange(record, 4 + size, record.length);
            long session = 0;
            try {
                session = restore(data);
                return action.run(session, data, position);
            } finally {
                close(session);
                Arrays.fill(data, (byte) 0);
            }
        } finally {
            Arrays.fill(record, (byte) 0);
        }
    }

    private CompletableFuture<Shared> update(Shared expected, Action action) {
        return submit(() -> {
            if (expected == null || expected != current || !Arrays.equals(sealed, store.read()))
                throw new Failure(STALE);
            return read(sealed, action);
        });
    }

    CompletableFuture<Shared> save(Shared expected, String id, String text, Position position) {
        return update(expected, (session, data, old) -> {
            if (id == null || text == null || !UTF_8.newEncoder().canEncode(text)) throw new Failure(INVALID);
            check(edit(session, id.getBytes(UTF_8), text.getBytes(UTF_8)));
            return commit(session, position, null);
        });
    }

    CompletableFuture<Shared> move(Shared expected, Position position) {
        return update(expected, (session, data, old) -> commit(session, position, data));
    }

    CompletableFuture<Shared> exchange(Shared expected) {
        return exchange(expected, Collections.emptySet());
    }

    CompletableFuture<Shared> exchange(Shared expected, Set<String> editedDuringExchange) {
        return update(expected, (session, data, position) -> {
            check(sync(session, relay));
            if (!editedDuringExchange.isEmpty()) {
                Shared incoming = new Shared(json(snapshot(session)), position);
                for (String id : editedDuringExchange) {
                    if (!expected.pages.get(id).equals(incoming.pages.get(id)))
                        throw new Failure(CONFLICT);
                }
            }
            return commit(session, position, null);
        });
    }
}
