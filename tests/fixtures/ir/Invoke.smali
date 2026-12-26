.class public LInvoke;
.super Ljava/lang/Object;
.implements Ljava/lang/Runnable;

.method public static make()LInvoke;
    .registers 2

    new-instance v0, LInvoke;

    invoke-direct {v0}, LInvoke;-><init>()V

    return-object v0
.end method

.method public run()V
    .registers 3

    invoke-static {}, LInvoke;->make()LInvoke;

    move-result-object v0

    invoke-interface {p0}, Ljava/lang/Runnable;->run()V

    invoke-virtual {v0}, Ljava/lang/Object;->hashCode()I

    move-result v1

    return-void
.end method
