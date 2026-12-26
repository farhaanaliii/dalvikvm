.class public LIntegerMinMaxBehavior;
.super Ljava/lang/Object;

.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method

.method public static main([Ljava/lang/String;)V
    .registers 4
    sget-object v0, Ljava/lang/System;->out:Ljava/io/PrintStream;
    const/4 v1, 0x3
    const/4 v2, -0x2
    invoke-static {v1, v2}, Ljava/lang/Math;->min(II)I
    move-result v1
    invoke-virtual {v0, v1}, Ljava/io/PrintStream;->println(I)V
    const/4 v1, -0x5
    const/4 v2, -0x5
    invoke-static {v1, v2}, Ljava/lang/Math;->min(II)I
    move-result v1
    invoke-virtual {v0, v1}, Ljava/io/PrintStream;->println(I)V
    const/4 v1, 0x3
    const/4 v2, -0x2
    invoke-static {v1, v2}, Ljava/lang/Math;->max(II)I
    move-result v1
    invoke-virtual {v0, v1}, Ljava/io/PrintStream;->println(I)V
    const v1, -0x80000000
    const v2, 0x7fffffff
    invoke-static {v1, v2}, Ljava/lang/Math;->max(II)I
    move-result v1
    invoke-virtual {v0, v1}, Ljava/io/PrintStream;->println(I)V
    const v1, -0x80000000
    const v2, 0x7fffffff
    invoke-static {v1, v2}, Ljava/lang/Math;->min(II)I
    move-result v1
    invoke-virtual {v0, v1}, Ljava/io/PrintStream;->println(I)V
    return-void
.end method
