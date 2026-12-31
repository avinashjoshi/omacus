package com.omacus.notebook;

import static android.view.ViewGroup.LayoutParams.MATCH_PARENT;
import static android.view.ViewGroup.LayoutParams.WRAP_CONTENT;

import android.app.Dialog;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.text.InputType;
import android.view.Gravity;
import android.view.View;
import android.view.WindowManager;
import android.view.inputmethod.EditorInfo;
import android.widget.Button;
import android.widget.CheckBox;
import android.widget.EditText;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;

final class SyncDialog extends Dialog {
    private final NotebookActivity host;
    private final Notebook notebook;
    private final Join join;
    private final LinearLayout body;
    private final int gap;
    private String previous;

    SyncDialog(NotebookActivity host, Notebook notebook) {
        super(host);
        this.host = host;
        this.notebook = notebook;
        join = notebook.join;
        gap = host.size(R.dimen.space_2);
        int pad = host.size(R.dimen.space_4);
        body = host.column();
        body.setPadding(pad, pad, pad, pad);
        ScrollView scroll = new ScrollView(host);
        scroll.addView(body);
        GradientDrawable panel = new GradientDrawable();
        panel.setColor(host.getColor(R.color.side));
        panel.setCornerRadius(host.size(R.dimen.radius_md));
        getWindow().setBackgroundDrawable(panel);
        getWindow().setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE);
        scroll.setImportantForAutofill(View.IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS);
        scroll.setImportantForContentCapture(View.IMPORTANT_FOR_CONTENT_CAPTURE_NO_EXCLUDE_DESCENDANTS);
        setContentView(scroll);
    }

    @Override protected void onStart() {
        super.onStart();
        int width = host.getWindowManager().getCurrentWindowMetrics().getBounds().width();
        getWindow().setLayout(Math.min(host.dp(400), width - gap * 4), WRAP_CONTENT);
        join.visible = true;
        render();
        join.poll();
    }

    @Override protected void onStop() {
        join.visible = false;
        if (!host.isChangingConfigurations()) join.cancel();
        super.onStop();
    }

    void render() {
        SharedPages shared = notebook.shared;
        String state = shared.linked() ? shared.status() : join.step + ":" + join.approved + ":" + join.error;
        if (state.equals(previous)) return;
        previous = state;
        body.removeAllViews();
        if (shared.linked()) {
            getWindow().clearFlags(WindowManager.LayoutParams.FLAG_SECURE);
            heading("Sync");
            note(shared.detail(), shared.failed || shared.stale || shared.review ? R.color.danger : R.color.dim);
            if (shared.canExchange()) primary(shared.retryExchange() ? "Try again" : "Sync now", v -> {
                dismiss();
                shared.exchange();
            });
            if (shared.failed && !shared.stale) primary("Try again", v -> shared.retry());
            secondary("Done");
        } else if (notebook.localOnly) {
            heading("Sync couldn’t open");
            note("You’re using local pages. Reopen the app to try Sync again.", R.color.dim);
            secondary("Done");
        } else {
            if (join.step == Join.Step.CODE || join.step == Join.Step.MATCH)
                getWindow().addFlags(WindowManager.LayoutParams.FLAG_SECURE);
            else getWindow().clearFlags(WindowManager.LayoutParams.FLAG_SECURE);
            switch (join.step) {
                case CODE: code(); break;
                case REQUESTING: heading("Requesting approval…"); break;
                case MATCH: compare(); break;
                case PICK: pick(); break;
                case SAVING: heading("Saving the link…"); break;
                case RETRY:
                    heading("Link not saved");
                    primary("Try again", v -> join.confirm());
                    break;
            }
            if (join.error != null) note(join.error, R.color.danger);
            secondary(join.step == Join.Step.SAVING || join.step == Join.Step.RETRY ? "Close" : "Cancel");
        }
    }

    private void code() {
        heading("Join a notebook");
        note("On a linked device, open Sync and choose Add a phone or computer. Enter its one-time code here.", R.color.dim);
        EditText code = new EditText(host);
        host.style(code, "", R.dimen.type_title, R.color.fg);
        code.setSaveEnabled(false);
        code.setHint("Join code");
        code.setHintTextColor(host.getColor(R.color.dim));
        code.setBackground(host.background(R.color.bg));
        code.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
            | InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD);
        code.setTypeface(Typeface.MONOSPACE);
        code.setImeOptions(EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING | EditorInfo.IME_FLAG_NO_EXTRACT_UI);
        body.addView(code, MATCH_PARENT, WRAP_CONTENT);
        primary("Request approval", v -> join.request(code.getText().toString()));
    }

    private void compare() {
        heading("Compare both devices");
        note("Check the numbers and four words. If they match, approve this Android device on the other screen.", R.color.dim);
        TextView numbers = host.label(join.invite.numbers, R.dimen.type_display, R.color.fg);
        numbers.setGravity(Gravity.CENTER);
        body.addView(numbers, MATCH_PARENT, WRAP_CONTENT);
        note(join.invite.words, R.color.fg).setGravity(Gravity.CENTER);
        if (join.approved) primary("Numbers and words match", v -> join.matched());
        else note("Waiting for approval…", R.color.dim);
    }

    private void pick() {
        heading("Copy local pages?");
        note("Only checked pages will be copied to the shared notebook. Originals stay on this device.", R.color.dim);
        for (Book.Page page : join.choices.values()) {
            CheckBox box = new CheckBox(host);
            host.style(box, page.title(), R.dimen.type_body, R.color.fg);
            box.setSingleLine(false);
            box.setMaxLines(3);
            String preview = page.text.trim();
            if (!preview.isEmpty()) box.setText(preview);
            box.setChecked(join.selected.contains(page.id));
            box.setOnCheckedChangeListener((button, checked) -> {
                if (checked) join.selected.add(page.id);
                else join.selected.remove(page.id);
            });
            body.addView(box, MATCH_PARENT, WRAP_CONTENT);
        }
        primary("Join notebook", v -> join.confirm());
    }

    private void heading(String text) {
        body.addView(host.label(text, R.dimen.type_title, R.color.fg), MATCH_PARENT, WRAP_CONTENT);
    }

    private TextView note(String text, int color) {
        TextView note = host.label(text, R.dimen.type_body, color);
        note.setSingleLine(false);
        note.setMinHeight(0);
        note.setPadding(gap, 0, gap, gap);
        body.addView(note, MATCH_PARENT, WRAP_CONTENT);
        return note;
    }

    private void primary(String text, View.OnClickListener action) {
        Button button = host.button(text, action);
        button.setBackground(host.background(R.color.accent));
        button.setTextColor(host.getColor(R.color.on_accent));
        button.setSingleLine(false);
        LinearLayout.LayoutParams params = new LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT);
        params.topMargin = gap;
        body.addView(button, params);
    }

    private void secondary(String text) {
        body.addView(host.button(text, v -> dismiss()), MATCH_PARENT, WRAP_CONTENT);
    }
}
