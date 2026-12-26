.class public LFields;
.super Ljava/lang/Object;

.field public static count:I

.field public name:Ljava/lang/String;

.method public bump()Ljava/lang/String;
    .registers 3

    sget v0, LFields;->count:I

    add-int/lit8 v0, v0, 0x1

    sput v0, LFields;->count:I

    iget-object v1, p0, LFields;->name:Ljava/lang/String;

    const-class v2, LFields;

    iput-object v1, p0, LFields;->name:Ljava/lang/String;

    return-object v1
.end method
