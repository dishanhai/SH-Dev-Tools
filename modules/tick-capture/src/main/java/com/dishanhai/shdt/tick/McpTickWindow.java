package com.dishanhai.shdt.tick;

import java.io.IOException;
import java.nio.file.*;
import java.nio.channels.*;
import java.util.UUID;
import java.util.concurrent.*;
import java.util.logging.Logger;

/** Only completed server ticks contribute; file I/O never holds the tick counter monitor. */
final class McpTickWindow implements AutoCloseable {
    private final Path dir;
    private final FileChannel lock;
    private final String id = UUID.randomUUID().toString();
    private final ScheduledExecutorService writer;
    private long n, sum, max, seq;
    private boolean warned;
    McpTickWindow(Path dir) throws IOException {
        if (!dir.isAbsolute()) throw new IllegalArgumentException("absolute directory required");
        this.dir=dir;
        if (dir.toString().startsWith("\\\\") || !Files.isDirectory(dir, LinkOption.NOFOLLOW_LINKS) || !dir.toRealPath().equals(dir.toAbsolutePath().normalize())) throw new IOException("existing private local directory required");
        lock=FileChannel.open(dir.resolve("publisher.lock"),StandardOpenOption.CREATE,StandardOpenOption.WRITE,LinkOption.NOFOLLOW_LINKS);
        try { if(lock.tryLock()==null) throw new IOException("already in use"); }
        catch(IOException|RuntimeException ex) { lock.close(); throw ex; }
        writer=Executors.newSingleThreadScheduledExecutor(r->{Thread t=new Thread(r,"SHDT MCP publisher"); t.setDaemon(true); return t;});
        writer.scheduleWithFixedDelay(()->publish(false),0,1,TimeUnit.SECONDS);
    }
    synchronized void add(long us) { n++;sum+=us;max=Math.max(max,us); }
    private void publish(boolean stop) {
        long count,total,peak;
        synchronized(this) { count=n;total=sum;peak=max;n=sum=max=0; }
        if(stop) count=0;
        String json="{\"schema\":\"shdt.game.v1\",\"session_id\":\""+id+"\",\"seq\":"+(++seq)+",\"sampled_at_ms\":"+System.currentTimeMillis()
            +",\"state\":\""+(stop?"stopped":"running")+"\",\"tick_count\":"+count+",\"tick_mean_us\":"+(count==0?"null":Long.toString(total/count))
            +",\"tick_max_us\":"+(count==0?"null":Long.toString(peak))+"}";
        Path temp=null;
        try {
            temp=Files.createTempFile(dir,"snapshot-",".tmp");
            Files.writeString(temp,json);
            Files.move(temp,dir.resolve("snapshot.json"),StandardCopyOption.ATOMIC_MOVE,StandardCopyOption.REPLACE_EXISTING);
            warned=false;
        } catch(IOException e) {
            if(!warned) Logger.getLogger("SHDT").warning("MCP snapshot unavailable: "+e.getClass().getSimpleName());
            warned=true;
        } finally { if(temp!=null) try { Files.deleteIfExists(temp); } catch(IOException ignored) {} }
    }
    public void close() {
        writer.execute(()->{try { publish(true); } finally { try { lock.close(); } catch(IOException ignored) {} }});
        writer.shutdown();
        try { writer.awaitTermination(1,TimeUnit.SECONDS); } catch(InterruptedException e) { Thread.currentThread().interrupt(); }
    }
}
