interface BaseDefinition {
    default boolean isProgram() {
        return false;
    }

    default String kind() {
        return "base";
    }
}

interface ProgramDefinition extends BaseDefinition {
    @Override
    default boolean isProgram() {
        return true;
    }

    @Override
    default String kind() {
        return "program";
    }
}

abstract class MemberBase implements BaseDefinition {
}

final class ProgramMember extends MemberBase implements ProgramDefinition {
}

interface Delegating {
    default String value() {
        return "interface";
    }
}

class ConcreteBase {
    public String value() {
        return "class";
    }
}

final class ConcreteWins extends ConcreteBase implements Delegating {
}

public class InterfaceDefaultBehavior {
    public static void main(String[] args) {
        ProgramMember member = new ProgramMember();
        System.out.println("program=" + member.isProgram());
        System.out.println("kind=" + member.kind());
        System.out.println("concrete=" + new ConcreteWins().value());
    }
}
