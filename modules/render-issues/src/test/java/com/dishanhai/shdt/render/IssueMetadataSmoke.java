package com.dishanhai.shdt.render;

import com.google.gson.JsonArray;
import com.google.gson.JsonObject;
import com.google.gson.JsonParser;
import java.nio.file.Files;
import java.nio.file.Path;

public final class IssueMetadataSmoke {
    public static void main(String[] args) throws Exception {
        Path dir = Path.of("build", "reports", "render-issues");
        Files.createDirectories(dir);
        Path folder = Files.createTempDirectory(dir, "smoke-");
        Path manifest = folder.resolve(IssueMetadata.FILE);
        var metadata = new JsonObject();
        metadata.addProperty("issue", "unclassified");
        metadata.addProperty("classification", "unclassified");
        var frames = new JsonArray();
        frames.add("frame-1.png");
        metadata.add("frames", frames);
        IssueMetadata.write(manifest, metadata);
        if (IssueMetadata.readLabel(folder).kind() != IssueMetadata.Kind.UNCLASSIFIED) throw new AssertionError("unclassified");

        var label = new IssueMetadata.Label(IssueMetadata.Kind.CUSTOM, "　色带　", " 移动镜头可复现 ");
        IssueMetadata.updateLabel(folder, label);
        if (!IssueMetadata.readLabel(folder).equals(label)) throw new AssertionError("custom label / UTF-8");
        IssueMetadata.updateLabel(folder, new IssueMetadata.Label(IssueMetadata.Kind.MOIRE, "ignored", ""));
        try (var input = Files.newBufferedReader(manifest)) {
            var updated = JsonParser.parseReader(input).getAsJsonObject();
            if (!updated.get("issue").getAsString().equals("moire") || updated.has("custom_label") || updated.has("note")
                    || !updated.get("frames").equals(frames)) throw new AssertionError("capture metadata lost");
        }
        System.out.println("Verified unclassified, custom and built-in render issue labels: " + manifest.toAbsolutePath());
    }
}
