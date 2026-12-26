.class public LControl;
.super Ljava/lang/Object;

.method public static pick(I)I
    .registers 4

    packed-switch p0, :pswitch_data

    const/4 v0, 0x0

    goto :done

    :case_one
    const/4 v0, 0x1

    goto :done

    :case_two
    const/4 v0, 0x2

    :done
    return v0

    :pswitch_data
    .packed-switch 0x1
        :case_one
        :case_two
    .end packed-switch
.end method

.method public static sparse(I)I
    .registers 4

    sparse-switch p0, :sswitch_data

    const/4 v0, 0x0

    return v0

    :case_big
    const/16 v0, 0x64

    return v0

    :sswitch_data
    .sparse-switch
        -0x5 -> :case_big
        0x64 -> :case_big
    .end sparse-switch
.end method

.method public static table()[I
    .registers 3

    const/4 v0, 0x3

    new-array v0, v0, [I

    fill-array-data v0, :array_data

    array-length v1, v0

    aget v1, v0, v1

    return-object v0

    :array_data
    .array-data 4
        0x7
        0x8
        0x9
    .end array-data
.end method
