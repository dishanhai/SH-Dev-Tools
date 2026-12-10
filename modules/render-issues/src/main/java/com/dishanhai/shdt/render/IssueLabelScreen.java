package com.dishanhai.shdt.render;

import net.minecraft.Util;
import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.GuiGraphics;
import net.minecraft.client.gui.components.Button;
import net.minecraft.client.gui.components.CycleButton;
import net.minecraft.client.gui.components.EditBox;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.network.chat.Component;

import java.io.IOException;
import java.nio.file.Path;

final class IssueLabelScreen extends Screen {
    private final Path path;
    private IssueMetadata.Kind selected;
    private String initialCustom, initialNote;
    private EditBox custom, note;
    private Button save;
    private boolean writing;
    private Component status = Component.empty();

    IssueLabelScreen(Path path, IssueMetadata.Label label) {
        super(t("editor"));
        this.path = path;
        selected = label.kind();
        initialCustom = label.custom();
        initialNote = label.note();
    }

    @Override
    protected void init() {
        if (custom != null) initialCustom = custom.getValue();
        if (note != null) initialNote = note.getValue();
        int boxWidth = Math.min(310, width - 24);
        int x = (width - boxWidth) / 2;
        int y = (height - 132) / 2;
        addRenderableWidget(CycleButton.builder((IssueMetadata.Kind kind) -> t("kind." + kind.id()))
                .withValues(IssueMetadata.Kind.values()).withInitialValue(selected)
                .create(x, y, boxWidth, 20, t("category"), (button, kind) -> {
                    selected = kind;
                    update();
                }));
        custom = addRenderableWidget(new EditBox(font, x, y + 26, boxWidth, 20, t("custom")));
        custom.setMaxLength(64);
        custom.setHint(t("custom"));
        custom.setValue(initialCustom);
        custom.setResponder(value -> update());
        note = addRenderableWidget(new EditBox(font, x, y + 52, boxWidth, 20, t("note")));
        note.setMaxLength(500);
        note.setHint(t("note"));
        note.setValue(initialNote);
        save = addRenderableWidget(Button.builder(t("save"), button -> saveLabel())
                .bounds(x, y + 80, (boxWidth - 6) / 2, 20).build());
        addRenderableWidget(Button.builder(t("later"), button -> onClose())
                .bounds(x + (boxWidth + 6) / 2, y + 80, (boxWidth - 6) / 2, 20).build());
        update();
    }

    private void update() {
        boolean needsCustom = selected == IssueMetadata.Kind.CUSTOM;
        custom.setEditable(needsCustom);
        if (save != null) save.active = !writing && (!needsCustom || !custom.getValue().isBlank());
    }

    private void saveLabel() {
        IssueMetadata.Label label = new IssueMetadata.Label(selected, custom.getValue(), note.getValue());
        Minecraft client = minecraft;
        writing = true;
        update();
        Util.ioPool().execute(() -> {
            try {
                IssueMetadata.updateLabel(path, label);
                client.execute(() -> {
                    if (client.screen == this) onClose();
                });
            } catch (IOException | RuntimeException failure) {
                com.mojang.logging.LogUtils.getLogger().error("Cannot update SHDT issue labels", failure);
                client.execute(() -> {
                    writing = false;
                    status = t("edit_failed");
                    update();
                });
            }
        });
    }

    @Override
    public void render(GuiGraphics graphics, int mouseX, int mouseY, float partialTick) {
        renderBackground(graphics);
        graphics.drawCenteredString(font, title, width / 2, (height - 132) / 2 - 16, 0xffffff);
        graphics.drawCenteredString(font, status, width / 2, (height - 132) / 2 + 107, 0xffaaaa);
        super.render(graphics, mouseX, mouseY, partialTick);
    }

    @Override
    public boolean isPauseScreen() { return false; }

    private static Component t(String key) { return Component.translatable("shdt.render_issues." + key); }
}
