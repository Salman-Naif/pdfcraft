package ai.storyteller.pdfcraft;

import android.app.Activity;
import android.content.Context;
import android.database.Cursor;
import android.net.Uri;
import android.os.Bundle;
import android.os.CancellationSignal;
import android.os.Handler;
import android.os.Looper;
import android.os.ParcelFileDescriptor;
import android.print.PageRange;
import android.print.PrintAttributes;
import android.print.PrintDocumentAdapter;
import android.print.PrintDocumentInfo;
import android.print.PrintManager;
import android.provider.OpenableColumns;
import android.util.Base64;
import android.util.Log;
import android.webkit.MimeTypeMap;
import android.webkit.WebResourceResponse;
import android.widget.Toast;

import androidx.annotation.NonNull;
import androidx.webkit.WebViewAssetLoader;

import org.json.JSONException;
import org.json.JSONObject;

import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Set;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

/**
 * Files in and out of the page. The messages are described in crates/ui-egui/src/native_host.rs.
 * Documents the user opens are copied to the cache and served to the page under
 * {@link #INCOMING_PATH}; files the page sends are collected in the cache, then saved or printed.
 */
final class FileBridge implements WebViewAssetLoader.PathHandler {
    static final String INCOMING_PATH = "/incoming/";

    interface Host {
        /** Ask the user where to save; the answer goes to {@link #destinationChosen}. */
        boolean askDestination(String name, String mime);

        void runScript(String script);
    }

    /** A file on its way out of the page. */
    private static final class Outgoing {
        final long id;
        final String name;
        final String mime;
        final boolean print;
        final File file;
        OutputStream out;
        String error;

        Outgoing(long id, String name, String mime, boolean print, File file) {
            this.id = id;
            this.name = name;
            this.mime = mime;
            this.print = print;
            this.file = file;
        }
    }

    private final Activity activity;
    private final Host host;
    private final Handler main = new Handler(Looper.getMainLooper());
    /** All file work, in order. */
    private final ExecutorService io = Executors.newSingleThreadExecutor();
    private final File incoming;
    private final File outgoing;

    // Used only on the io thread.
    private final Map<Long, Outgoing> receiving = new HashMap<>();
    private long nextFile;

    // Used only on the main thread.
    private final List<JSONObject> beforeReady = new ArrayList<>();
    private final ArrayDeque<Outgoing> toSave = new ArrayDeque<>();
    private Outgoing saving;
    private boolean ready;

    FileBridge(Activity activity, Host host) {
        this.activity = activity;
        this.host = host;
        incoming = new File(activity.getCacheDir(), "incoming");
        outgoing = new File(activity.getCacheDir(), "outgoing");
        io.execute(() -> {
            clear(incoming);
            clear(outgoing);
        });
    }

    void close() {
        io.shutdown();
    }

    /** The page died: a new one will say when it is ready. */
    void pageGone() {
        ready = false;
        toSave.clear();
        saving = null;
    }

    // Into the page.

    void open(Uri uri) {
        io.execute(() -> {
            String name = displayName(uri);
            File file = new File(incoming, Long.toString(nextFile++));
            try (InputStream in = activity.getContentResolver().openInputStream(uri); OutputStream out = new FileOutputStream(file)) {
                if (in == null) {
                    throw new IOException("no stream");
                }
                copy(in, out);
            } catch (IOException | RuntimeException e) {
                // Providers throw all sorts of runtime exceptions through here.
                Log.w(MainActivity.TAG, "can't read a shared file", e);
                main.post(() -> Toast.makeText(activity, R.string.cannot_read, Toast.LENGTH_LONG).show());
                return;
            }
            JSONObject message = json("type", "open", "url", INCOMING_PATH + file.getName(), "name", name);
            main.post(() -> {
                if (ready) {
                    tell(message);
                } else {
                    beforeReady.add(message);
                }
            });
        });
    }

    @Override
    public WebResourceResponse handle(@NonNull String path) {
        if (path.matches("\\d{1,18}")) {
            try {
                InputStream file = new FileInputStream(new File(incoming, path));
                Log.i(MainActivity.TAG, "served incoming file " + path);
                return new WebResourceResponse("application/pdf", null, file);
            } catch (IOException e) {
                Log.w(MainActivity.TAG, "no incoming file " + path);
            }
        }
        return new WebResourceResponse(null, null, null);
    }

    private String displayName(Uri uri) {
        try (Cursor c = activity.getContentResolver().query(uri, new String[] {OpenableColumns.DISPLAY_NAME}, null, null, null)) {
            if (c != null && c.moveToFirst() && c.getString(0) != null) {
                return c.getString(0);
            }
        } catch (RuntimeException e) {
            Log.w(MainActivity.TAG, "a shared file has no name", e);
        }
        return "document.pdf";
    }

    // Out of the page.

    void receive(String text) {
        JSONObject message;
        String type;
        try {
            message = new JSONObject(text == null ? "" : text);
            type = message.getString("type");
        } catch (JSONException e) {
            Log.w(MainActivity.TAG, "unreadable message from the page");
            return;
        }
        if (type.equals("ready")) {
            ready = true;
            Log.i(MainActivity.TAG, "page ready");
            for (JSONObject waiting : beforeReady) {
                tell(waiting);
            }
            beforeReady.clear();
            return;
        }
        long id = message.optLong("id", -1);
        io.execute(() -> {
            switch (type) {
                case "begin":
                    begin(id, message);
                    break;
                case "chunk":
                    chunk(id, message.optString("data"));
                    break;
                case "end":
                    end(id);
                    break;
                default:
                    break;
            }
        });
    }

    private void begin(long id, JSONObject message) {
        String mime = message.optString("mime", "application/octet-stream");
        Outgoing file = new Outgoing(id, message.optString("name", "document.pdf"), mime,
            message.optString("kind").equals("print"), new File(outgoing, Long.toString(nextFile++)));
        receiving.put(id, file);
        try {
            file.out = new FileOutputStream(file.file);
        } catch (IOException e) {
            file.error = e.getMessage();
        }
    }

    private void chunk(long id, String data) {
        Outgoing file = receiving.get(id);
        if (file == null || file.error != null) {
            return;
        }
        try {
            file.out.write(Base64.decode(data, Base64.DEFAULT));
        } catch (IOException | IllegalArgumentException e) {
            file.error = String.valueOf(e.getMessage());
        }
    }

    private void end(long id) {
        Outgoing file = receiving.remove(id);
        if (file == null) {
            return;
        }
        try {
            if (file.out != null) {
                file.out.close();
            }
        } catch (IOException e) {
            file.error = String.valueOf(e.getMessage());
        }
        main.post(() -> {
            if (file.error != null) {
                finish(file, "failed", file.error);
            } else if (file.print) {
                print(file);
            } else {
                toSave.add(file);
                saveNext();
            }
        });
    }

    /** One "save as" screen at a time. */
    private void saveNext() {
        if (saving != null || toSave.isEmpty()) {
            return;
        }
        saving = toSave.remove();
        if (!host.askDestination(saving.name, saving.mime)) {
            Outgoing file = saving;
            saving = null;
            finish(file, "failed", "no app can save files");
            saveNext();
        }
    }

    void destinationChosen(Uri uri) {
        Outgoing file = saving;
        saving = null;
        if (file == null) {
            return;
        }
        if (uri == null) {
            finish(file, "cancelled", null);
        } else {
            io.execute(() -> {
                String error = null;
                // "wt": a longer file being replaced must not keep its tail.
                try (InputStream in = new FileInputStream(file.file); OutputStream out = activity.getContentResolver().openOutputStream(uri, "wt")) {
                    if (out == null) {
                        throw new IOException("no stream");
                    }
                    copy(in, out);
                } catch (IOException | RuntimeException e) {
                    Log.w(MainActivity.TAG, "save failed", e);
                    error = String.valueOf(e.getMessage());
                }
                String failure = error;
                main.post(() -> finish(file, failure == null ? "saved" : "failed", failure));
            });
        }
        saveNext();
    }

    private void finish(Outgoing file, String status, String error) {
        io.execute(() -> delete(file.file));
        try {
            tell(json("type", "result", "status", status, "error", error).put("id", file.id));
        } catch (JSONException e) {
            Log.w(MainActivity.TAG, "unanswered file", e);
        }
    }

    private void print(Outgoing file) {
        PrintManager printing = (PrintManager) activity.getSystemService(Context.PRINT_SERVICE);
        if (printing == null) {
            finish(file, "failed", "printing is not available");
            return;
        }
        try {
            printing.print(file.name, new PdfAdapter(file), null);
        } catch (RuntimeException e) {
            finish(file, "failed", String.valueOf(e.getMessage()));
        }
    }

    /** Hands the finished PDF to the print system as it is. */
    private final class PdfAdapter extends PrintDocumentAdapter {
        private final Outgoing file;

        PdfAdapter(Outgoing file) {
            this.file = file;
        }

        @Override
        public void onLayout(PrintAttributes old, PrintAttributes now, CancellationSignal cancel, LayoutResultCallback callback, Bundle extras) {
            if (cancel.isCanceled()) {
                callback.onLayoutCancelled();
                return;
            }
            callback.onLayoutFinished(
                new PrintDocumentInfo.Builder(file.name).setContentType(PrintDocumentInfo.CONTENT_TYPE_DOCUMENT).build(), false);
        }

        @Override
        public void onWrite(PageRange[] pages, ParcelFileDescriptor destination, CancellationSignal cancel, WriteResultCallback callback) {
            io.execute(() -> {
                try (InputStream in = new FileInputStream(file.file);
                     OutputStream out = new FileOutputStream(destination.getFileDescriptor())) {
                    copy(in, out);
                    main.post(() -> callback.onWriteFinished(new PageRange[] {PageRange.ALL_PAGES}));
                } catch (IOException e) {
                    main.post(() -> callback.onWriteFailed(e.getMessage()));
                }
            });
        }

        @Override
        public void onFinish() {
            finish(file, "saved", null);
        }
    }

    // Helpers.

    private void tell(JSONObject message) {
        host.runScript("window.dispatchEvent(new CustomEvent('pdfcraft-native',{detail:" + JSONObject.quote(message.toString()) + "}))");
    }

    private static JSONObject json(String... pairs) {
        Map<String, String> map = new HashMap<>();
        for (int i = 0; i + 1 < pairs.length; i += 2) {
            if (pairs[i + 1] != null) {
                map.put(pairs[i], pairs[i + 1]);
            }
        }
        return new JSONObject(map);
    }

    /** The page asks for file extensions (".pdf"); Android's picker filters by MIME type. */
    static String[] mimeTypes(String[] accept) {
        Set<String> types = new LinkedHashSet<>();
        for (String entry : accept) {
            for (String item : entry.split(",")) {
                String t = item.trim().toLowerCase(Locale.ROOT);
                if (t.isEmpty()) {
                    continue;
                }
                String type = t.startsWith(".") ? MimeTypeMap.getSingleton().getMimeTypeFromExtension(t.substring(1)) : t;
                if (type == null) {
                    // A type Android can't name would be greyed out, so filter nothing.
                    return new String[0];
                }
                types.add(type);
            }
        }
        return types.toArray(new String[0]);
    }

    private static void copy(InputStream in, OutputStream out) throws IOException {
        byte[] buffer = new byte[1 << 16];
        int n;
        while ((n = in.read(buffer)) > 0) {
            out.write(buffer, 0, n);
        }
    }

    private static void clear(File dir) {
        File[] old = dir.listFiles();
        if (old != null) {
            for (File file : old) {
                delete(file);
            }
        }
        if (!dir.isDirectory() && !dir.mkdirs()) {
            Log.w(MainActivity.TAG, "can't create " + dir.getName());
        }
    }

    private static void delete(File file) {
        if (!file.delete()) {
            Log.w(MainActivity.TAG, "can't delete " + file.getName());
        }
    }
}
