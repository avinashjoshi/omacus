package com.omacus.notebook;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Typeface;
import android.text.Editable;
import android.text.InputFilter;
import android.text.InputType;
import android.text.Layout;
import android.text.TextPaint;
import android.text.TextUtils;
import android.text.TextWatcher;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.inputmethod.EditorInfo;
import android.widget.EditText;

final class Editor extends EditText {
    private final Notebook notebook;
    private final TextPaint ink, hint;
    private final int inset;
    private String pageId;
    private boolean switching, shared;
    private int column;
    private int[] starts = {0};

    Editor(Context context, Notebook notebook) {
        super(context);
        this.notebook = notebook;
        inset = getResources().getDimensionPixelSize(R.dimen.space_4);
        setBackground(null);
        setSaveEnabled(false);
        setImportantForAutofill(IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS);
        setImportantForContentCapture(IMPORTANT_FOR_CONTENT_CAPTURE_NO_EXCLUDE_DESCENDANTS);
        setGravity(Gravity.TOP | Gravity.START);
        setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_MULTI_LINE
            | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS);
        setImeOptions(EditorInfo.IME_FLAG_NO_EXTRACT_UI | EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING);
        setFilters(new InputFilter[]{(source, start, end, dest, dstart, dend) -> {
            if (switching || TextUtils.indexOf(source, '\r', start, end) < 0) return null;
            return source.subSequence(start, end).toString().replace("\r\n", "\n").replace('\r', '\n');
        }});
        setHint("18 × 24");
        setTextColor(context.getColor(R.color.fg));
        setHintTextColor(context.getColor(R.color.dim));
        setHighlightColor(context.getColor(R.color.sel));
        setTypeface(Typeface.createFromAsset(context.getAssets(), "JetBrainsMono-Regular.ttf"));
        setTextSize(TypedValue.COMPLEX_UNIT_PX, getResources().getDimension(R.dimen.type_title));
        setLineSpacing(getResources().getDimension(R.dimen.space_3), 1);
        setBreakStrategy(Layout.BREAK_STRATEGY_SIMPLE);
        ink = new TextPaint(getPaint());
        ink.setColor(context.getColor(R.color.accent));
        hint = new TextPaint(ink);
        hint.setColor(context.getColor(R.color.dim));
        addTextChangedListener(new TextWatcher() {
            public void beforeTextChanged(CharSequence s, int start, int count, int after) {}
            public void onTextChanged(CharSequence s, int start, int before, int count) {}
            public void afterTextChanged(Editable s) {
                String text = s.toString();
                starts = new int[1 + (int)text.chars().filter(c -> c == '\n').count()];
                for (int i = 1; i < starts.length; i++) {
                    starts[i] = text.indexOf('\n', starts[i - 1]) + 1;
                }
                if (bound()) notebook.edit(text, getSelectionStart(), getSelectionEnd());
            }
        });
    }

    void show(Book.Page page, boolean reopen) {
        if (reopen || !page.id.equals(pageId)) {
            switching = true;
            pageId = page.id;
            shared = notebook.sharing();
            setText(page.text);
            setSelection(page.start, page.end);
            switching = false;
            requestFocus();
            post(() -> bringPointIntoView(getSelectionEnd()));
        }
        invalidate();
    }

    private boolean bound() {
        return !switching && pageId != null && isAttachedToWindow() && notebook.ready()
            && shared == notebook.sharing() && pageId.equals(notebook.current().id);
    }

    @Override protected void onSelectionChanged(int start, int end) {
        super.onSelectionChanged(start, end);
        if (bound() && start >= 0 && end >= 0) {
            notebook.edit(getText().toString(), start, end);
        }
    }

    int line() {
        int index = java.util.Arrays.binarySearch(starts, Math.max(0, getSelectionEnd()));
        return index >= 0 ? index : -index - 2;
    }

    String answer() {
        int i = line();
        return notebook.lines == null || i >= notebook.lines.values.length ? null : notebook.lines.values[i];
    }

    @Override protected void onSizeChanged(int w, int h, int oldw, int oldh) {
        super.onSizeChanged(w, h, oldw, oldh);
        column = Math.min(w * 2 / 5, Math.round(ink.measureText("0") * 30));
        setPadding(inset, inset, column + inset, inset);
        post(() -> {
            if (getSelectionEnd() >= 0) bringPointIntoView(getSelectionEnd());
        });
    }

    @Override protected void onDraw(Canvas canvas) {
        super.onDraw(canvas);
        Layout layout = getLayout();
        Book.Answers lines = notebook.lines;
        if (layout == null || lines == null || column <= inset) return;
        for (int i = 0; i < Math.min(lines.values.length, starts.length); i++) {
            boolean limited = lines.limited.get(i);
            if (!limited && lines.values[i] == null) continue;
            int row = layout.getLineForOffset(starts[i]);
            float y = getTotalPaddingTop() + layout.getLineBaseline(row);
            if (y < getScrollY()) continue;
            if (y > getScrollY() + getHeight() + getLineHeight()) break;
            TextPaint paint = limited ? hint : ink;
            String text = limited ? "Timed out" : lines.values[i];
            String display = TextUtils.ellipsize(text, paint, column - inset, TextUtils.TruncateAt.END).toString();
            canvas.drawText(display, getScrollX() + getWidth() - inset - paint.measureText(display), y, paint);
        }
    }
}
