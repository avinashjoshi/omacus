package com.omacus.notebook;

import android.security.keystore.KeyGenParameterSpec;
import android.security.keystore.KeyProperties;
import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.nio.ByteBuffer;
import java.nio.file.Files;
import java.nio.file.NoSuchFileException;
import java.security.GeneralSecurityException;
import java.security.KeyStore;
import java.util.Arrays;
import javax.crypto.Cipher;
import javax.crypto.KeyGenerator;
import javax.crypto.SecretKey;
import javax.crypto.spec.GCMParameterSpec;

final class SyncStore {
    static final String ALIAS = "com.omacus.notebook.sync.v1";
    private static final int IV = 12, TAG = 16, LIMIT = 16 * 1024 * 1024;
    private final File file;

    SyncStore(File directory) {
        file = new File(directory, "sync.v1");
    }

    byte[] read() throws IOException {
        try {
            long length = Files.size(file.toPath());
            if (length <= IV + TAG || length > LIMIT) throw new IOException();
            return Files.readAllBytes(file.toPath());
        } catch (NoSuchFileException missing) {
            return null;
        }
    }

    private SecretKey key(boolean create) throws GeneralSecurityException, IOException {
        KeyStore store = KeyStore.getInstance("AndroidKeyStore");
        store.load(null);
        SecretKey key = (SecretKey) store.getKey(ALIAS, null);
        if (key != null) return key;
        if (!create || store.containsAlias(ALIAS)) throw new GeneralSecurityException();
        KeyGenerator generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore");
        generator.init(new KeyGenParameterSpec.Builder(ALIAS,
                KeyProperties.PURPOSE_ENCRYPT | KeyProperties.PURPOSE_DECRYPT)
            .setKeySize(256)
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .build());
        return generator.generateKey();
    }

    byte[] open(byte[] sealed) throws GeneralSecurityException, IOException {
        Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
        cipher.init(Cipher.DECRYPT_MODE, key(false), new GCMParameterSpec(TAG * 8, sealed, 0, IV));
        return cipher.doFinal(sealed, IV, sealed.length - IV);
    }

    byte[] save(byte[] plain, byte[] previous) throws GeneralSecurityException, IOException {
        if (!Arrays.equals(previous, read())) throw new ForegroundSync.Failure(ForegroundSync.STALE);
        if (plain.length == 0 || plain.length > LIMIT - IV - TAG) throw new IOException();
        Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
        cipher.init(Cipher.ENCRYPT_MODE, key(previous == null));
        if (cipher.getIV().length != IV) throw new GeneralSecurityException();
        byte[] sealed = ByteBuffer.allocate(IV + plain.length + TAG)
            .put(cipher.getIV()).put(cipher.doFinal(plain)).array();
        File pending = new File(file.getParentFile(), "sync.tmp");
        try {
            try (FileOutputStream stream = new FileOutputStream(pending)) {
                stream.write(sealed);
                stream.getFD().sync();
            }
            if (!pending.renameTo(file)) throw new IOException();
        } finally {
            if (pending.isFile()) pending.delete();
        }
        return sealed;
    }
}
