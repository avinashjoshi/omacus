package com.omacus.notebook;

import static android.view.View.GONE;
import static android.view.View.VISIBLE;
import static android.view.ViewGroup.LayoutParams.MATCH_PARENT;
import static android.view.ViewGroup.LayoutParams.WRAP_CONTENT;

import android.app.Activity;
import android.app.Dialog;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Intent;
import android.content.res.ColorStateList;
import android.content.res.Configuration;
import android.graphics.Insets;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.graphics.drawable.RippleDrawable;
import android.os.Build;
import android.os.Bundle;
import android.text.Editable;
import android.text.TextUtils;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.View;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.widget.Button;
import android.widget.HorizontalScrollView;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;
import android.window.OnBackInvokedCallback;
import android.window.OnBackInvokedDispatcher;
import java.util.HashMap;
import java.util.Map;

public class NotebookActivity extends Activity {
    private final Runnable render = this::render;
    private final Map<String, Button> rows = new HashMap<>();
    private Notebook notebook;
    private Typeface inter;
    private Editor editor;
    private LinearLayout sidebar, content, list;
    private TextView title, line, location, loading;
    private Button back, pages, copy, retry, local, sync;
    private SyncDialog syncDialog;
    private int generation, replacement;
    private Dialog picker;
    private int gap, inset, touch;
    private String selected;
    private boolean openingQuick, keyboardPending;
    private Runnable unregisterBack;

    Notebook openNotebook() {
        return Notebook.get(this);
    }

    @Override protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        notebook = openNotebook();
        inter = Typeface.createFromAsset(getAssets(), "Inter-Regular.ttf");
        gap = size(R.dimen.space_2);
        inset = size(R.dimen.space_4);
        touch = size(R.dimen.space_5) * 2;
        getWindow().setDecorFitsSystemWindows(false);
        LinearLayout root = column();
        root.setBackgroundColor(getColor(R.color.bg));
        root.setOnApplyWindowInsetsListener((view, bars) -> {
            Insets bounds = bars.getInsets(WindowInsets.Type.systemBars()
                | WindowInsets.Type.displayCutout() | WindowInsets.Type.ime());
            view.setPadding(bounds.left, bounds.top, bounds.right, bounds.bottom);
            return WindowInsets.CONSUMED;
        });
        retry = button("", v -> notebook.retry());
        retry.setTextColor(getColor(R.color.danger));
        root.addView(retry, MATCH_PARENT, WRAP_CONTENT);
        local = button("Open local pages", v -> notebook.openLocal());
        root.addView(local, MATCH_PARENT, WRAP_CONTENT);
        loading = label("Opening pages…", R.dimen.type_body, R.color.dim);
        loading.setGravity(Gravity.CENTER);
        root.addView(loading, MATCH_PARENT, MATCH_PARENT);
        content = new LinearLayout(this) {
            @Override protected void onMeasure(int width, int height) {
                boolean wide = MeasureSpec.getSize(width) >= dp(680);
                sidebar.setVisibility(wide ? VISIBLE : GONE);
                pages.setVisibility(wide ? GONE : VISIBLE);
                title.setGravity(wide ? Gravity.CENTER_VERTICAL : Gravity.CENTER);
                location.setGravity(title.getGravity());
                super.onMeasure(width, height);
            }
        };
        root.addView(content, MATCH_PARENT, MATCH_PARENT);
        sidebar = column();
        sidebar.setBackgroundColor(getColor(R.color.side));
        sidebar.setPadding(gap, 0, gap, 0);
        list = column();
        ScrollView scroll = new ScrollView(this);
        scroll.addView(list);
        sidebar.addView(scroll, new LinearLayout.LayoutParams(MATCH_PARENT, 0, 1));
        divider(sidebar);
        sync = button("Sync", v -> showSync());
        sidebar.addView(sync, MATCH_PARENT, WRAP_CONTENT);
        content.addView(sidebar, dp(240), MATCH_PARENT);

        LinearLayout page = column();
        content.addView(page, new LinearLayout.LayoutParams(0, MATCH_PARENT, 1));
        LinearLayout top = bar();
        back = button("Back", v -> goBack());
        top.addView(back);
        pages = button("Pages", v -> showPages());
        top.addView(pages);
        title = label("", R.dimen.type_title, R.color.fg);
        title.setGravity(Gravity.CENTER);
        LinearLayout heading = column();
        heading.setMinimumHeight(touch);
        heading.setGravity(Gravity.CENTER_VERTICAL);
        heading.addView(title, MATCH_PARENT, WRAP_CONTENT);
        location = label("", R.dimen.type_caption, R.color.dim);
        location.setMinHeight(0);
        heading.addView(location, MATCH_PARENT, WRAP_CONTENT);
        heading.setOnClickListener(v -> showSync());
        top.addView(heading, flexible());
        top.addView(button("New page", v -> choose(null, false)));
        page.addView(top);
        divider(page);
        editor = new Editor(this, notebook);
        page.addView(editor, new LinearLayout.LayoutParams(MATCH_PARENT, 0, 1));
        divider(page);
        page.addView(actions());
        content.addOnLayoutChangeListener((v, l, t, r, b, ol, ot, or, ob) -> {
            if (sidebar.getVisibility() == VISIBLE && picker != null) picker.dismiss();
        });
        setContentView(root);
        int light = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS
            | WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS;
        int night = getResources().getConfiguration().uiMode & Configuration.UI_MODE_NIGHT_MASK;
        getWindow().getInsetsController().setSystemBarsAppearance(
            night == Configuration.UI_MODE_NIGHT_YES ? 0 : light, light);
        if (saved == null) handleIntent(getIntent());
        else keyboardPending = saved.getBoolean("keyboardPending");
        notebook.attach(render);
        if (saved != null && saved.getBoolean("sync") && notebook.ready()) showSync();
    }

    @Override protected void onSaveInstanceState(Bundle out) {
        super.onSaveInstanceState(out);
        out.putBoolean("keyboardPending", keyboardPending);
        out.putBoolean("sync", syncDialog != null && syncDialog.isShowing());
    }

    @Override protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        handleIntent(intent);
    }

    private void handleIntent(Intent intent) {
        if (!QuickWidget.ACTION.equals(intent.getAction()) || intent.getData() != null
                || (intent.getFlags() & Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY) != 0) return;
        if (picker != null) picker.dismiss();
        if (syncDialog != null) syncDialog.dismiss();
        openingQuick = true;
        keyboardPending = true;
        notebook.openQuick();
    }

    @Override public void onWindowFocusChanged(boolean focused) {
        super.onWindowFocusChanged(focused);
        if (focused) showKeyboardIfReady();
    }

    private void showKeyboardIfReady() {
        if (!keyboardPending || !hasWindowFocus() || !editor.isShown()) return;
        if (!editor.requestFocus()) return;
        keyboardPending = false;
        getWindow().getInsetsController().show(WindowInsets.Type.ime());
    }

    @Override public void onBackPressed() {
        if (notebook.ready() && notebook.state.returnTo != null) goBack();
        else super.onBackPressed();
    }

    private void showBack(boolean available) {
        back.setVisibility(available ? VISIBLE : GONE);
        if (Build.VERSION.SDK_INT < 33) return;
        if (available && unregisterBack == null) {
            OnBackInvokedCallback callback = this::onBackPressed;
            OnBackInvokedDispatcher dispatcher = getOnBackInvokedDispatcher();
            dispatcher.registerOnBackInvokedCallback(OnBackInvokedDispatcher.PRIORITY_DEFAULT, callback);
            unregisterBack = () -> dispatcher.unregisterOnBackInvokedCallback(callback);
        } else if (!available && unregisterBack != null) {
            unregisterBack.run();
            unregisterBack = null;
        }
    }

    private LinearLayout actions() {
        LinearLayout bar = bar();
        line = label("", R.dimen.type_body, R.color.dim);
        bar.addView(line);
        Button multiply = button("×", v -> {
            Editable text = editor.getText();
            int a = editor.getSelectionStart(), b = editor.getSelectionEnd();
            text.replace(Math.min(a, b), Math.max(a, b), "×");
        });
        multiply.setContentDescription("Multiply");
        multiply.setTextSize(TypedValue.COMPLEX_UNIT_PX, size(R.dimen.type_display));
        bar.addView(multiply);
        HorizontalScrollView answer = new HorizontalScrollView(this);
        copy = button("", v -> {
            String value = editor.answer();
            if (value == null) return;
            getSystemService(ClipboardManager.class).setPrimaryClip(ClipData.newPlainText("Answer", value));
            copy.announceForAccessibility("Copied " + value);
            copy.setText("Copied " + value);
        });
        answer.addView(copy);
        bar.addView(answer, flexible());
        bar.addView(button("Done", v -> {
            keyboardPending = false;
            getWindow().getInsetsController().hide(WindowInsets.Type.ime());
        }));
        return bar;
    }

    private void goBack() {
        String shared = notebook.shared.active;
        if (shared != null) choose(shared, true);
        else choose(notebook.state.returnTo, false);
    }

    private void choose(String id, boolean shared) {
        if (picker != null) picker.dismiss();
        notebook.switchTo(id, shared);
        keyboardPending = true;
        editor.post(this::showKeyboardIfReady);
    }

    private void showSync() {
        if (picker != null) picker.dismiss();
        if (syncDialog != null && syncDialog.isShowing()) return;
        syncDialog = new SyncDialog(this, notebook);
        syncDialog.show();
    }

    private void showPages() {
        picker = new Dialog(this);
        ScrollView scroll = new ScrollView(this);
        LinearLayout items = column();
        items.setBackgroundColor(getColor(R.color.side));
        items.setPadding(gap, gap, gap, gap);
        populate(items);
        divider(items);
        items.addView(button("Sync", v -> showSync()), MATCH_PARENT, WRAP_CONTENT);
        items.setMinimumWidth(dp(240));
        scroll.addView(items);
        picker.setContentView(scroll);
        picker.setOnDismissListener(dialog -> picker = null);
        picker.show();
    }

    private void populate(LinearLayout items) {
        if (notebook.shared.linked()) {
            items.addView(label("Shared", R.dimen.type_body, R.color.dim));
            for (Book.Page page : notebook.shared.pages.values()) addRow(items, page, true);
        }
        items.addView(label("On this device", R.dimen.type_body, R.color.dim));
        for (Book.Page page : notebook.state.pages.values()) addRow(items, page, false);
    }

    private String key(String id, boolean shared) {
        return (shared ? "shared:" : "local:") + id;
    }

    private void addRow(LinearLayout items, Book.Page page, boolean shared) {
        String id = page.id;
        Button row = button(page.title(), v -> choose(id, shared));
        row.setGravity(Gravity.START | Gravity.CENTER_VERTICAL);
        row.setSelected(notebook.sharing() == shared && id.equals(notebook.current().id));
        row.setTextColor(getColor(row.isSelected() ? R.color.fg : R.color.dim));
        if (row.isSelected()) {
            row.setBackground(background(R.color.sel));
            GradientDrawable mark = new GradientDrawable();
            mark.setColor(getColor(R.color.accent));
            mark.setSize(dp(3), inset);
            row.setCompoundDrawablesRelativeWithIntrinsicBounds(mark, null, null, null);
            row.setCompoundDrawablePadding(gap);
        }
        items.addView(row, MATCH_PARENT, WRAP_CONTENT);
        if (items == list) rows.put(key(id, shared), row);
    }

    private void render() {
        boolean loaded = notebook.ready();
        SharedPages shared = notebook.shared;
        boolean blocked = notebook.protectedError || notebook.missing;
        boolean writeError = notebook.failed || shared.failed;
        retry.setVisibility(writeError || blocked ? VISIBLE : GONE);
        retry.setText(shared.stale ? "Not saved. Review changes"
            : notebook.missing ? "Shared page missing. Try again"
            : notebook.protectedError ? "Couldn’t open Sync. Try again"
            : loaded ? "Not saved. Try again" : "Couldn’t open pages. Try again");
        retry.setOnClickListener(v -> {
            if (shared.failed && !shared.stale) shared.retry();
            else if (shared.stale) showSync();
            else notebook.retry();
        });
        local.setVisibility(blocked ? VISIBLE : GONE);
        loading.setVisibility(!loaded && !blocked && !notebook.failed ? VISIBLE : GONE);
        content.setVisibility(loaded ? VISIBLE : GONE);
        if (!loaded) return;
        Book.Page page = notebook.current();
        boolean remote = notebook.sharing();
        String key = key(page.id, remote);
        boolean switched = !key.equals(selected);
        if (switched || generation != shared.generation) {
            selected = key;
            generation = shared.generation;
            rows.clear();
            list.removeAllViews();
            populate(list);
        }
        if (syncDialog != null && syncDialog.isShowing()) syncDialog.render();
        boolean linked = shared.linked();
        title.setMinHeight(linked ? 0 : touch);
        location.setVisibility(linked ? VISIBLE : GONE);
        String status = linked ? shared.status() : "";
        location.setText(remote ? "Shared · " + status : "On this device");
        location.setTextColor(getColor(remote && (shared.failed || shared.stale || shared.review)
            ? R.color.danger : R.color.dim));
        sync.setText(linked ? "Sync · " + status : "Sync");
        showBack(notebook.state.returnTo != null);
        boolean replace = replacement != notebook.replacement;
        replacement = notebook.replacement;
        editor.show(page, switched || replace || openingQuick);
        openingQuick = false;
        if (keyboardPending) editor.post(this::showKeyboardIfReady);
        String name = page.title();
        if (!name.contentEquals(title.getText())) {
            title.setText(name);
            rows.get(key).setText(name);
        }
        line.setText("Line " + (editor.line() + 1));
        line.setContentDescription(notebook.lines != null && notebook.lines.limited.get(editor.line())
            ? line.getText() + ". Timed out. Try a smaller calculation." : null);
        String value = editor.answer();
        copy.setVisibility(value == null ? GONE : VISIBLE);
        copy.setText(value == null ? "" : "Copy " + value);
    }

    @Override protected void onResume() {
        super.onResume();
        notebook.foreground = true;
        notebook.join.poll();
    }

    @Override protected void onPause() {
        notebook.foreground = false;
        notebook.shared.pause();
        notebook.flush();
        super.onPause();
    }

    @Override protected void onDestroy() {
        notebook.detach(render);
        if (unregisterBack != null) unregisterBack.run();
        if (picker != null) picker.dismiss();
        if (syncDialog != null) syncDialog.dismiss();
        super.onDestroy();
    }

    int dp(int value) {
        return Math.round(value * getResources().getDisplayMetrics().density);
    }

    int size(int token) {
        return getResources().getDimensionPixelSize(token);
    }

    private LinearLayout.LayoutParams flexible() {
        return new LinearLayout.LayoutParams(0, WRAP_CONTENT, 1);
    }

    LinearLayout column() {
        LinearLayout view = new LinearLayout(this);
        view.setOrientation(LinearLayout.VERTICAL);
        return view;
    }

    private LinearLayout bar() {
        LinearLayout bar = new LinearLayout(this);
        bar.setGravity(Gravity.CENTER_VERTICAL);
        bar.setPadding(gap, 0, gap, 0);
        return bar;
    }

    private void divider(LinearLayout parent) {
        View divider = new View(this);
        divider.setBackgroundColor(getColor(R.color.line));
        parent.addView(divider, MATCH_PARENT, 1);
    }

    TextView label(String text, int type, int color) {
        TextView label = new TextView(this);
        label.setGravity(Gravity.CENTER_VERTICAL);
        style(label, text, type, color);
        return label;
    }

    Button button(String text, View.OnClickListener action) {
        Button button = new Button(this);
        button.setAllCaps(false);
        button.setStateListAnimator(null);
        button.setElevation(0);
        button.setBackground(background(android.R.color.transparent));
        button.setMinWidth(touch);
        button.setMinimumWidth(touch);
        button.setOnClickListener(action);
        style(button, text, R.dimen.type_body, R.color.accent);
        return button;
    }

    RippleDrawable background(int color) {
        GradientDrawable shape = new GradientDrawable();
        shape.setColor(getColor(color));
        shape.setCornerRadius(size(R.dimen.radius_sm));
        return new RippleDrawable(ColorStateList.valueOf(getColor(R.color.accent)), shape, null);
    }

    void style(TextView view, String text, int type, int color) {
        view.setTypeface(inter);
        view.setTextSize(TypedValue.COMPLEX_UNIT_PX, size(type));
        view.setTextColor(getColor(color));
        view.setSingleLine(true);
        view.setEllipsize(TextUtils.TruncateAt.END);
        view.setMinHeight(touch);
        view.setPadding(gap, 0, gap, 0);
        view.setText(text);
    }
}
