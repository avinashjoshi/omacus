package com.omacus.notebook;

import static java.nio.charset.StandardCharsets.UTF_8;

import java.io.ByteArrayInputStream;
import java.io.DataInputStream;
import java.io.DataOutputStream;
import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.NoSuchFileException;
import java.util.BitSet;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.Map;
import java.util.UUID;
import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

final class Book {
    static {
        System.loadLibrary("notebook");
    }

    private static native long open(byte[] saved);
    private static native void close(long handle);
    private static native boolean write(long handle, byte[] id, byte[] text);
    private static native byte[] snapshot(long handle);
    private static native byte[] save(long handle);
    private static native byte[] answers(long handle, byte[] id, long revision);

    static final class Page {
        static final String QUICK = "local-quick-calculation";
        final String id, text;
        final int start, end;

        Page() {
            this(UUID.randomUUID().toString(), "", 0, 0);
        }

        Page(String id, String text, int start, int end) {
            this.id = id;
            this.text = text;
            boolean valid = boundary(text, start) && boundary(text, end);
            this.start = valid ? start : text.length();
            this.end = valid ? end : text.length();
        }

        private static boolean boundary(String text, int offset) {
            return offset >= 0 && offset <= text.length()
                && (offset == text.length() || !Character.isLowSurrogate(text.charAt(offset)));
        }

        String title() {
            if (QUICK.equals(id)) return "Quick calculation";
            int line = text.indexOf('\n');
            String first = text.substring(0, line < 0 ? text.length() : line).trim();
            return first.isEmpty() ? "Untitled page" : first;
        }
    }

    static final class State {
        final Map<String, Page> pages = new LinkedHashMap<>();
        String active, returnTo;

        State() {}

        State(State current) {
            pages.putAll(current.pages);
            active = current.active;
            returnTo = current.returnTo;
        }

        void openQuick() {
            if (!Page.QUICK.equals(active)) returnTo = active;
            active = Page.QUICK;
            Page previous = pages.get(active);
            String text = previous == null ? "" : previous.text;
            if (!text.isEmpty() && !text.endsWith("\n")) text += "\n";
            pages.put(active, new Page(active, text, text.length(), text.length()));
        }

        void add() {
            Page page = new Page();
            pages.put(page.id, page);
            active = page.id;
        }
    }

    private final File file;
    private final Map<String, String> applied = new HashMap<>();
    private long handle;
    private byte[] document;
    private boolean saved;

    Book(File directory) {
        file = new File(directory, "notebook");
    }

    private static void require(boolean ok) throws IOException {
        if (!ok) throw new IOException("Invalid notebook");
    }

    private static JSONObject json(byte[] bytes) throws IOException, JSONException {
        require(bytes != null);
        return new JSONObject(new String(bytes, UTF_8));
    }

    static final class Calculator {
        private long handle;
        private final byte[] id = "current".getBytes(UTF_8);

        Answers evaluate(String text, long revision) throws IOException, JSONException {
            if (handle == 0) {
                handle = open(null);
                require(handle != 0 && write(handle, id, null));
            }
            require(UTF_8.newEncoder().canEncode(text) && write(handle, id, text.getBytes(UTF_8)));
            return values(handle, "current", revision);
        }
    }

    static final class Answers {
        final String[] values;
        final BitSet limited = new BitSet();

        Answers(JSONObject result) throws JSONException, IOException {
            JSONArray lines = result.getJSONArray("lines");
            values = new String[lines.length()];
            for (int i = 0; i < values.length; i++) {
                if (!lines.isNull(i)) values[i] = lines.getString(i);
            }
            JSONArray indices = result.optJSONArray("limited");
            if (indices == null) return;
            for (int i = 0; i < indices.length(); i++) {
                int line = indices.getInt(i);
                require(line >= 0 && line < values.length && values[line] == null);
                limited.set(line);
            }
        }
    }

    private static Answers values(long handle, String id, long revision) throws IOException, JSONException {
        JSONObject result = json(answers(handle, id.getBytes(UTF_8), revision));
        require(result.getString("id").equals(id) && result.getLong("revision") == revision);
        return new Answers(result);
    }

    State load() throws IOException, JSONException {
        disconnect();
        document = null;
        saved = false;
        byte[] bytes;
        try {
            bytes = Files.readAllBytes(file.toPath());
        } catch (NoSuchFileException missing) {
            State state = new State();
            state.add();
            return state;
        }
        DataInputStream input = new DataInputStream(new ByteArrayInputStream(bytes));
        require(input.readInt() == 1);
        int length = input.readInt();
        require(length > 0 && length < input.available());
        byte[] metadata = new byte[length];
        input.readFully(metadata);
        document = new byte[input.available()];
        input.readFully(document);
        JSONObject header = json(metadata);
        State state = new State();
        state.active = header.getString("active");
        JSONArray ranges = header.getJSONArray("pages");
        try {
            connect();
            require(ranges.length() == applied.size());
            for (int i = 0; i < ranges.length(); i++) {
                JSONArray range = ranges.getJSONArray(i);
                String id = range.getString(0);
                require(applied.containsKey(id) && !state.pages.containsKey(id));
                state.pages.put(id, new Page(id, applied.get(id), range.getInt(1), range.getInt(2)));
            }
            require(state.pages.containsKey(state.active));
            saved = true;
            return state;
        } catch (IOException | JSONException failure) {
            disconnect();
            throw failure;
        }
    }

    private void connect() throws IOException, JSONException {
        handle = open(document);
        require(handle != 0);
        JSONArray pages = json(snapshot(handle)).getJSONArray("pages");
        for (int i = 0; i < pages.length(); i++) {
            JSONObject page = pages.getJSONObject(i);
            applied.put(page.getString("id"), page.getString("text"));
        }
    }

    private void disconnect() {
        if (handle != 0) close(handle);
        handle = 0;
        applied.clear();
    }

    Answers evaluate(State state, long revision) throws IOException, JSONException {
        try {
            if (handle == 0) connect();
            boolean changed = false;
            for (Page page : state.pages.values()) {
                String previous = applied.get(page.id);
                if (page.text.equals(previous)) continue;
                byte[] id = page.id.getBytes(UTF_8);
                if (previous == null) require(write(handle, id, null));
                require(UTF_8.newEncoder().canEncode(page.text));
                require(write(handle, id, page.text.getBytes(UTF_8)));
                applied.put(page.id, page.text);
                changed = true;
            }
            Answers values = values(handle, state.active, revision);
            if (changed) {
                byte[] next = save(handle);
                require(next != null && next.length > 0);
                document = next;
                saved = false;
            }
            return values;
        } catch (IOException | JSONException failure) {
            disconnect();
            throw failure;
        }
    }

    void persist(State state) throws IOException, JSONException {
        JSONArray pages = new JSONArray();
        for (Page page : state.pages.values()) {
            pages.put(new JSONArray().put(page.id).put(page.start).put(page.end));
        }
        byte[] metadata = new JSONObject().put("active", state.returnTo == null ? state.active : state.returnTo)
            .put("pages", pages).toString().getBytes(UTF_8);
        File pending = new File(file.getParentFile(), "notebook.tmp");
        try {
            try (FileOutputStream stream = new FileOutputStream(pending);
                 DataOutputStream output = new DataOutputStream(stream)) {
                output.writeInt(1);
                output.writeInt(metadata.length);
                output.write(metadata);
                output.write(document);
                output.flush();
                stream.getFD().sync();
            }
            if (!pending.renameTo(file)) throw new IOException("Could not replace notebook");
            saved = true;
        } finally {
            if (pending.isFile()) pending.delete();
        }
    }

    byte[] savedDocument() throws IOException {
        require(saved && document != null);
        return document.clone();
    }
}
