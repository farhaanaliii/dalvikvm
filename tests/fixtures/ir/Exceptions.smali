.class public LExceptions;
.super Ljava/lang/Object;

.method public static guard(Ljava/lang/Object;)I
    .registers 4

    monitor-enter p0

    :try_start
    check-cast p0, Ljava/lang/String;

    instance-of v0, p0, Ljava/lang/CharSequence;

    monitor-exit p0

    return v0

    :catch_all
    move-exception v1

    monitor-exit p0

    throw v1

    .catchall {:try_start .. :catch_all} :catch_all
.end method

.method public static compare(JJ)I
    .registers 7

    cmp-long v0, p0, p2

    return v0
.end method

.method public static pair()[Ljava/lang/String;
    .registers 4

    const-string v0, "a"

    const-string v1, "b"

    filled-new-array {v0, v1}, [Ljava/lang/String;

    move-result-object v2

    const/4 v0, 0x0

    aget-object v1, v2, v0

    aput-object v1, v2, v0

    return-object v2
.end method
