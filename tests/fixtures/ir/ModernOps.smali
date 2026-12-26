.class public LModernOps;
.super Ljava/lang/Object;

.field public static value:I

.method public static handle()Ljava/lang/invoke/MethodHandle;
    .registers 1

    const-method-handle v0, static-get@LModernOps;->value:I

    return-object v0
.end method

.method public static type()Ljava/lang/invoke/MethodType;
    .registers 1

    const-method-type v0, (I)Ljava/lang/String;

    return-object v0
.end method

.method public static poly(Ljava/lang/invoke/MethodHandle;Ljava/lang/Object;)Ljava/lang/Object;
    .registers 3

    invoke-polymorphic {p0, p1}, Ljava/lang/invoke/MethodHandle;->invoke(Ljava/lang/Object;)Ljava/lang/Object;, (Ljava/lang/Object;)Ljava/lang/Object;

    move-result-object v0

    return-object v0
.end method

.method public static custom()Ljava/lang/String;
    .registers 1

    invoke-custom {}, "makeConcatWithConstants"(Ljava/lang/String;)Ljava/lang/String;@Ljava/lang/invoke/StringConcatFactory;->makeConcatWithConstants(Ljava/lang/invoke/MethodHandles$Lookup;Ljava/lang/String;Ljava/lang/invoke/MethodType;Ljava/lang/String;[Ljava/lang/Object;)Ljava/lang/invoke/CallSite;("x")

    move-result-object v0

    return-object v0
.end method
