package com.dishanhai.shdt.render;

import com.google.gson.GsonBuilder;
import com.google.gson.JsonObject;
import com.google.gson.JsonParser;

import java.io.IOException;
import java.nio.file.AtomicMoveNotSupportedException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;

final class IssueMetadata {
    static final String FILE = "issue.json";

    enum Kind {
        UNCLASSIFIED, MOIRE, MOSAIC, ALIASING, FLICKER, BLUR, GHOSTING,
        DEPTH, Z_FIGHTING, MISSING_TEXTURE, COLOR_LIGHTING, SEAM, CUSTOM;

        String id() { return name().toLowerCase(java.util.Locale.ROOT); }
    }

    record Label(Kind kind, String custom, String note) {
        Label {
            custom = custom.strip();
            note = note.strip();
            if (kind == Kind.CUSTOM && custom.isEmpty()) throw new IllegalArgumentException("custom label required");
            if (kind != Kind.CUSTOM) custom = "";
        }
    }

    static Label readLabel(Path folder) throws IOException {
        try (var input = Files.newBufferedReader(folder.resolve(FILE))) {
            var metadata = JsonParser.parseReader(input).getAsJsonObject();
            return new Label(Kind.valueOf(metadata.get("issue").getAsString().toUpperCase(java.util.Locale.ROOT)),
                    metadata.has("custom_label") ? metadata.get("custom_label").getAsString() : "",
                    metadata.has("note") ? metadata.get("note").getAsString() : "");
        }
    }

    static void updateLabel(Path folder, Label label) throws IOException {
        JsonObject metadata;
        try (var input = Files.newBufferedReader(folder.resolve(FILE))) {
            metadata = JsonParser.parseReader(input).getAsJsonObject();
        }
        metadata.addProperty("issue", label.kind().id());
        metadata.addProperty("classification", label.kind() == Kind.UNCLASSIFIED ? "unclassified" : "manual");
        if (label.custom().isEmpty()) metadata.remove("custom_label");
        else metadata.addProperty("custom_label", label.custom());
        if (label.note().isEmpty()) metadata.remove("note");
        else metadata.addProperty("note", label.note());
        Path temporary = Files.createTempFile(folder, ".label-", ".json.tmp");
        try {
            write(temporary, metadata);
            try {
                Files.move(temporary, folder.resolve(FILE), StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING);
            } catch (AtomicMoveNotSupportedException unsupported) {
                Files.move(temporary, folder.resolve(FILE), StandardCopyOption.REPLACE_EXISTING);
            }
        } finally {
            Files.deleteIfExists(temporary);
        }
    }

    static void write(Path path, JsonObject metadata) throws IOException {
        try (var out = Files.newBufferedWriter(path)) {
            new GsonBuilder().setPrettyPrinting().create().toJson(metadata, out);
        }
    }
}
