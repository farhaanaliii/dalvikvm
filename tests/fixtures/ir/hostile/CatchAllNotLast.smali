.class public LCatchAllNotLast;
.super Ljava/lang/Object;
.method public static f()V
    .registers 2
    :try_start
    const/4 v0, 0x1
    :try_end
    goto :done
    :catch_all
    move-exception v1
    goto :done
    :catch_io
    move-exception v1
    :done
    return-void
    .catchall {:try_start .. :try_end} :catch_all
    .catch Ljava/io/IOException; {:try_start .. :try_end} :catch_io
.end method
