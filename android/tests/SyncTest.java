package com.omacus.notebook;

import static com.omacus.notebook.ForegroundSync.*;
import static java.nio.charset.StandardCharsets.UTF_8;

import android.app.Instrumentation;
import android.os.Bundle;
import java.io.File;
import java.nio.file.Files;
import java.security.KeyStore;
import java.util.Arrays;
import java.util.Collections;
import java.util.List;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.ExecutionException;
import java.util.concurrent.TimeUnit;
import org.json.JSONObject;

public final class SyncTest extends Instrumentation {
    private static final String QUICK = "local-quick-calculation";
    private Bundle args;
    private File directory;
    private SyncRelay control, relay;
    private SyncStore store;
    private ForegroundSync phone;

    @Override public void onCreate(Bundle arguments) {
        args = arguments;
        start();
    }

    @Override public void onStart() {
        Bundle result = new Bundle();
        String phase = args.getString("phase");
        try {
            directory = getTargetContext().getNoBackupFilesDir();
            store = new SyncStore(directory);
            control = new SyncRelay(Integer.parseInt(args.getString("control")));
            relay = new SyncRelay(Integer.parseInt(args.getString("relay")));
            phone = new ForegroundSync(store, relay);
            switch (phase) {
                case "join": join(); break;
                case "offline": offline(); break;
                case "retry": retry(); break;
                default: throw new AssertionError();
            }
            result.putString("passed", phase);
            finish(0, result);
        } catch (Throwable error) {
            StringBuilder detail = new StringBuilder(phase);
            for (Throwable e = error; e != null; e = e.getCause()) {
                detail.append(" ").append(e.getClass().getSimpleName());
                if (e instanceof Failure) detail.append(":").append(((Failure) e).status);
                for (StackTraceElement frame : e.getStackTrace()) {
                    if (frame.getClassName().startsWith("com.omacus.notebook."))
                        detail.append(" ").append(frame.getMethodName()).append(":").append(frame.getLineNumber());
                }
            }
            result.putString("failed", detail.toString());
            finish(1, result);
        }
    }

    private static void require(boolean ok) {
        if (!ok) throw new AssertionError();
    }

    private static <T> T await(CompletableFuture<T> task) throws Exception {
        return task.get(90, TimeUnit.SECONDS);
    }

    private static void expect(int status, CompletableFuture<?> task) throws Exception {
        try {
            await(task);
            throw new AssertionError();
        } catch (ExecutionException error) {
            if (!(error.getCause() instanceof Failure) || ((Failure) error.getCause()).status != status)
                throw error;
        }
    }

    private byte[] get(String path) {
        return control.send("GET".getBytes(UTF_8), path.getBytes(UTF_8), "[]".getBytes(UTF_8), new byte[0]);
    }

    private JSONObject desktop(String action) throws Exception {
        byte[] reply = get("/v1/" + action);
        require(reply != null && reply[0] == 0 && (reply[1] & 255) == 200);
        return new JSONObject(new String(reply, 2, reply.length - 2, UTF_8));
    }

    private static void add(Book.State state, String id, String text) {
        state.pages.put(id, new Book.Page(id, text, 0, 0));
    }

    private void join() throws Exception {
        require(await(phone.open()) == null);
        require(get("//example.invalid") == null);
        require(get("/v1/redirect") == null);
        require(get("/v1/large") == null);
        Book book = new Book(directory);
        Book.State state = new Book.State();
        state.active = "ferry";
        add(state, "ferry", "Ferry\n5 × 6");
        add(state, "normal_note", "Quick calculation\n2 × 4");
        add(state, QUICK, "Quick calculation\n7 + 3");
        add(state, "private_note", "Milk 14");
        require("30".equals(book.evaluate(state, 1).values[1]));
        book.persist(state);
        byte[] offline = book.savedDocument();
        File local = new File(directory, "notebook");
        byte[] original = Files.readAllBytes(local.toPath());
        JSONObject invite = desktop("start");
        Invitation request = await(phone.request(invite.getString("code"), "Android emulator"));
        require(!await(phone.approved(request)));
        JSONObject match = desktop("match");
        require(request.numbers.equals(match.getString("numbers")));
        require(request.words.equals(match.getString("words")));
        List<String> none = Collections.emptyList();
        expect(WAITING, phone.confirm(request, request.numbers, request.words, offline, none));
        desktop("approve");
        require(await(phone.approved(request)));
        expect(MISMATCH, phone.confirm(request, "wrong", request.words, offline, none));
        expect(INVALID, phone.confirm(request, request.numbers, request.words, offline,
            Arrays.asList("normal_note", QUICK)));
        require(store.read() == null);
        File blocked = new File(directory, "sync.tmp");
        require(blocked.mkdir());
        expect(PROTECTION, phone.confirm(request, request.numbers, request.words, offline,
            Arrays.asList("ferry", "normal_note")));
        require(store.read() == null && blocked.delete());
        Shared joined = await(phone.saveConfirmation(request));
        require(joined.pending && joined.pages.size() == 4);
        require(joined.pages.get("normal_note").equals("Quick calculation\n2 × 4"));
        require(!joined.pages.containsKey(QUICK) && !joined.pages.containsKey("private_note"));
        byte[] sealed = store.read();
        require(!new String(sealed, UTF_8).contains("Ferry"));
        String plain = new String(store.open(sealed), UTF_8);
        for (String excluded : Arrays.asList(QUICK, "7 + 3", "private_note", "Milk 14"))
            require(!plain.contains(excluded));
        expect(INVALID, phone.save(joined, "private_note", "Not shared", null));
        Shared synced = await(phone.exchange(joined));
        require(!synced.pending);
        desktop("return");
        byte[] previous = store.read();
        require(blocked.mkdir());
        expect(PROTECTION, phone.save(synced, "trip", "Trip\ntrain 18", new Position("trip", 7, 9, true)));
        require(Arrays.equals(previous, store.read()) && blocked.delete());
        Files.write(blocked.toPath(), Arrays.copyOf(previous, 12));
        require(Arrays.equals(original, Files.readAllBytes(local.toPath())));
    }

    private void offline() throws Exception {
        File pending = new File(directory, "sync.tmp");
        require(pending.length() == 12);
        Shared old = await(phone.open());
        require(!old.pending && old.pages.get("trip").equals("Trip\ntrain 8"));
        require(old.pages.get("map").equals("Map\nroute 3"));
        Position position = new Position("trip", 7, 9, true);
        Shared edit = await(phone.save(old, "trip", "Trip\ntrain 18", position));
        require(!pending.exists());
        byte[] saved = store.read();
        require(edit.pending);
        expect(OFFLINE, phone.exchange(edit));
        require(Arrays.equals(saved, store.read()));
    }

    private void retry() throws Exception {
        Shared restored = await(phone.open());
        require(restored.pending && restored.pages.get("trip").equals("Trip\ntrain 18"));
        Position p = restored.position;
        require(p.id.equals("trip") && p.start == 7 && p.end == 9 && p.editing);
        Shared moved = await(phone.move(restored, new Position("trip", 8, 8, false)));
        Shared updated = await(phone.exchange(moved));
        require(!updated.pending && updated.pages.get("map").equals("Map\nroute 7"));
        require(updated.position.start == 8 && !updated.position.editing);
        desktop("check");
        ForegroundSync other = new ForegroundSync(store, relay);
        Shared older = await(other.open());
        byte[] previous = store.read();
        File blocked = new File(directory, "sync.tmp");
        require(blocked.mkdir());
        expect(PROTECTION, phone.save(updated, "trip", "Trip\ntrain 19", null));
        require(Arrays.equals(previous, store.read()) && blocked.delete());
        Shared draft = await(phone.save(updated, "trip", "Trip\ntrain 19", null));
        byte[] saved = store.read();
        expect(STALE, phone.save(updated, "trip", "Old", null));
        expect(STALE, other.exchange(older));
        desktop("conflict");
        expect(CONFLICT, phone.exchange(draft));
        desktop("delete");
        expect(REVIEW, phone.exchange(draft));
        require(Arrays.equals(saved, store.read()));
        Shared retained = await(phone.open());
        require(retained.pending && retained.pages.get("trip").equals("Trip\ntrain 19"));
        desktop("finish");
        verifyProtection(saved, retained);
    }

    private void verifyProtection(byte[] saved, Shared retained) throws Exception {
        KeyStore keys = KeyStore.getInstance("AndroidKeyStore");
        keys.load(null);
        require(keys.getKey(SyncStore.ALIAS, null).getEncoded() == null);
        File file = new File(directory, "sync.v1");
        byte[] corrupt = saved.clone();
        corrupt[corrupt.length - 1] ^= 1;
        Files.write(file.toPath(), corrupt);
        expect(PROTECTION, phone.open());
        expect(STALE, phone.save(retained, "trip", "Old", null));
        require(Arrays.equals(corrupt, store.read()));
        Files.write(file.toPath(), saved);
        keys.deleteEntry(SyncStore.ALIAS);
        expect(PROTECTION, phone.open());
        expect(PROTECTION, phone.save(retained, "trip", "Old", null));
        require(!keys.containsAlias(SyncStore.ALIAS) && Arrays.equals(saved, store.read()));
    }
}
