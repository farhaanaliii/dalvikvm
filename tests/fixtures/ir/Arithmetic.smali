.class public LArithmetic;
.super Ljava/lang/Object;

.method public static compute(II)I
    .registers 5

    add-int v0, p0, p1

    add-int/lit8 v1, v0, 0x3

    neg-int v2, v1

    if-gez v2, :nonneg

    const/4 v0, -0x1

    goto :done

    :nonneg
    move v0, v2

    :done
    return v0
.end method
