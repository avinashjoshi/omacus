package com.omacus.notebook;

import static java.nio.charset.StandardCharsets.UTF_8;

import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.HttpURLConnection;
import java.net.URL;
import java.util.concurrent.ArrayBlockingQueue;
import java.util.concurrent.ExecutionException;
import java.util.concurrent.Future;
import java.util.concurrent.RejectedExecutionException;
import java.util.concurrent.ThreadPoolExecutor;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.TimeoutException;
import org.json.JSONArray;
import org.json.JSONException;

final class SyncRelay {
    private static final int LIMIT = 8 * 1024 * 1024;
    private static final ThreadPoolExecutor io = new ThreadPoolExecutor(
        1, 1, 0, TimeUnit.SECONDS, new ArrayBlockingQueue<>(1));
    private final String origin;

    SyncRelay() {
        origin = "https://sync.omacus.com";
    }

    SyncRelay(int loopbackPort) {
        if (loopbackPort < 1 || loopbackPort > 65535) throw new IllegalArgumentException();
        origin = "http://127.0.0.1:" + loopbackPort;
    }

    byte[] send(byte[] method, byte[] path, byte[] headers, byte[] body) {
        String verb = new String(method, UTF_8), route = new String(path, UTF_8);
        if (!verb.matches("GET|POST|PUT") || !route.matches("/v1/[a-z0-9/]+") ||
                body.length > LIMIT || (verb.equals("GET") && body.length != 0)) return null;
        Future<byte[]> task;
        try {
            task = io.submit(() -> request(verb, route, headers, body));
        } catch (RejectedExecutionException busy) {
            return null;
        }
        try {
            return task.get(20, TimeUnit.SECONDS);
        } catch (InterruptedException interrupted) {
            Thread.currentThread().interrupt();
        } catch (TimeoutException | ExecutionException failed) {
            return null;
        } finally {
            task.cancel(true);
        }
        return null;
    }

    private byte[] request(String verb, String path, byte[] headers, byte[] body)
            throws IOException, JSONException {
        HttpURLConnection connection = (HttpURLConnection) new URL(origin + path).openConnection();
        try {
            connection.setInstanceFollowRedirects(false);
            connection.setUseCaches(false);
            connection.setConnectTimeout(10000);
            connection.setReadTimeout(10000);
            connection.setRequestMethod(verb);
            JSONArray fields = new JSONArray(new String(headers, UTF_8));
            for (int i = 0; i < fields.length(); i++) {
                JSONArray field = fields.getJSONArray(i);
                connection.setRequestProperty(field.getString(0), field.getString(1));
            }
            if (body.length > 0) {
                connection.setDoOutput(true);
                connection.setFixedLengthStreamingMode(body.length);
                try (OutputStream out = connection.getOutputStream()) {
                    out.write(body);
                }
            }
            int status = connection.getResponseCode();
            if (status < 200 || (status >= 300 && status < 400) ||
                    connection.getContentLengthLong() > LIMIT) return null;
            try (InputStream in = status >= 400 ? connection.getErrorStream() : connection.getInputStream()) {
                if (in == null) return null;
                ByteArrayOutputStream response = new ByteArrayOutputStream();
                response.write(status >> 8);
                response.write(status);
                byte[] block = new byte[8192];
                for (int n; (n = in.read(block)) != -1;) {
                    if (Thread.currentThread().isInterrupted() || response.size() + n > LIMIT + 2) return null;
                    response.write(block, 0, n);
                }
                return response.toByteArray();
            }
        } finally {
            connection.disconnect();
        }
    }
}
