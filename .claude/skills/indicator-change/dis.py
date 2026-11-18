"""Minimal Java class-file reader (constant pool + bytecode listing). Read-only.
   dis.py pool  <class file>            constants: strings, numbers, classes, member refs
   dis.py code  <class file> [method]   bytecode of every (or the named) method
"""
import struct, sys

OPS = "nop aconst_null iconst_m1 iconst_0 iconst_1 iconst_2 iconst_3 iconst_4 iconst_5 lconst_0 lconst_1 fconst_0 fconst_1 fconst_2 dconst_0 dconst_1 bipush sipush ldc ldc_w ldc2_w iload lload fload dload aload iload_0 iload_1 iload_2 iload_3 lload_0 lload_1 lload_2 lload_3 fload_0 fload_1 fload_2 fload_3 dload_0 dload_1 dload_2 dload_3 aload_0 aload_1 aload_2 aload_3 iaload laload faload daload aaload baload caload saload istore lstore fstore dstore astore istore_0 istore_1 istore_2 istore_3 lstore_0 lstore_1 lstore_2 lstore_3 fstore_0 fstore_1 fstore_2 fstore_3 dstore_0 dstore_1 dstore_2 dstore_3 astore_0 astore_1 astore_2 astore_3 iastore lastore fastore dastore aastore bastore castore sastore pop pop2 dup dup_x1 dup_x2 dup2 dup2_x1 dup2_x2 swap iadd ladd fadd dadd isub lsub fsub dsub imul lmul fmul dmul idiv ldiv fdiv ddiv irem lrem frem drem ineg lneg fneg dneg ishl lshl ishr lshr iushr lushr iand land ior lor ixor lxor iinc i2l i2f i2d l2i l2f l2d f2i f2l f2d d2i d2l d2f i2b i2c i2s lcmp fcmpl fcmpg dcmpl dcmpg ifeq ifne iflt ifge ifgt ifle if_icmpeq if_icmpne if_icmplt if_icmpge if_icmpgt if_icmple if_acmpeq if_acmpne goto jsr ret tableswitch lookupswitch ireturn lreturn freturn dreturn areturn return getstatic putstatic getfield putfield invokevirtual invokespecial invokestatic invokeinterface invokedynamic new newarray anewarray arraylength athrow checkcast instanceof monitorenter monitorexit wide multianewarray ifnull ifnonnull goto_w jsr_w".split()
U1 = {16, 18, 21, 22, 23, 24, 25, 54, 55, 56, 57, 58, 169, 188}
U2 = {17, 19, 20, 132, 178, 179, 180, 181, 182, 183, 184, 187, 189, 192, 193}
BR = set(range(153, 169)) | {198, 199}
CPREF = {18, 19, 20, 178, 179, 180, 181, 182, 183, 184, 185, 186, 187, 189, 192, 193, 197}


class K:
    def __init__(s, b):
        s.b = b; p = 8
        n = struct.unpack_from(">H", b, p)[0]; p += 2
        s.cp = [None] * n; i = 1
        while i < n:
            t = b[p]; p += 1
            if t == 1:
                ln = struct.unpack_from(">H", b, p)[0]; p += 2
                s.cp[i] = ("utf", b[p:p + ln].decode("utf-8", "replace")); p += ln
            elif t == 3: s.cp[i] = ("int", struct.unpack_from(">i", b, p)[0]); p += 4
            elif t == 4: s.cp[i] = ("float", struct.unpack_from(">f", b, p)[0]); p += 4
            elif t == 5: s.cp[i] = ("long", struct.unpack_from(">q", b, p)[0]); p += 8; i += 1
            elif t == 6: s.cp[i] = ("double", struct.unpack_from(">d", b, p)[0]); p += 8; i += 1
            elif t in (7, 8, 16, 19, 20): s.cp[i] = ({7: "class", 8: "str", 16: "mtype", 19: "mod", 20: "pkg"}[t], struct.unpack_from(">H", b, p)[0]); p += 2
            elif t in (9, 10, 11, 12, 17, 18): s.cp[i] = ({9: "field", 10: "method", 11: "imethod", 12: "nat", 17: "dyn", 18: "indy"}[t],) + struct.unpack_from(">HH", b, p); p += 4
            elif t == 15: s.cp[i] = ("mh",) + struct.unpack_from(">BH", b, p); p += 3
            else: raise SystemExit("bad constant tag %d" % t)
            i += 1
        s.p = p

    def r(s, i):
        c = s.cp[i]
        if c is None: return "?"
        k = c[0]
        if k == "utf": return c[1]
        if k in ("int", "long"): return "%d (0x%X)" % (c[1], c[1] & 0xFFFFFFFFFFFFFFFF if k == "long" else c[1] & 0xFFFFFFFF)
        if k in ("float", "double"): return repr(c[1]) + ("f" if k == "float" else "d")
        if k == "str": return '"%s"' % s.r(c[1])
        if k in ("class", "mtype", "mod", "pkg"): return s.r(c[1])
        if k == "nat": return s.r(c[1]) + ":" + s.r(c[2])
        if k in ("field", "method", "imethod"): return s.r(c[1]) + "." + s.r(c[2])
        if k in ("dyn", "indy"): return "indy#%d %s" % (c[1], s.r(c[2]))
        return str(c)

    def members(s):
        b = s.b; p = s.p + 6
        n = struct.unpack_from(">H", b, p)[0]; p += 2 + 2 * n
        out = []
        for kind in ("field", "method"):
            n = struct.unpack_from(">H", b, p)[0]; p += 2
            for _ in range(n):
                acc, ni, di, na = struct.unpack_from(">HHHH", b, p); p += 8
                code = None
                for _ in range(na):
                    ai, ln = struct.unpack_from(">HI", b, p); p += 6
                    if s.r(ai) == "Code":
                        cl = struct.unpack_from(">I", b, p + 4)[0]
                        code = b[p + 8:p + 8 + cl]
                    p += ln
                out.append((kind, s.r(ni), s.r(di), code))
        return out

    def dis(s, code):
        p = 0; out = []
        while p < len(code):
            op = code[p]; nm = OPS[op] if op < len(OPS) else "op%d" % op; at = p; p += 1; arg = ""
            if op == 170:
                p = (p + 3) & ~3; d, lo, hi = struct.unpack_from(">iii", code, p); p += 12
                arg = "default->%d " % (at + d) + " ".join("%d->%d" % (lo + j, at + struct.unpack_from(">i", code, p + 4 * j)[0]) for j in range(hi - lo + 1)); p += 4 * (hi - lo + 1)
            elif op == 171:
                p = (p + 3) & ~3; d, n = struct.unpack_from(">ii", code, p); p += 8
                arg = "default->%d " % (at + d) + " ".join("%d->%d" % (struct.unpack_from(">i", code, p + 8 * j)[0], at + struct.unpack_from(">i", code, p + 8 * j + 4)[0]) for j in range(n)); p += 8 * n
            elif op == 196:
                o2 = code[p]; idx = struct.unpack_from(">H", code, p + 1)[0]; p += 3; arg = "%s %d" % (OPS[o2], idx)
                if o2 == 132: arg += " %d" % struct.unpack_from(">h", code, p)[0]; p += 2
            elif op == 16: arg = str(struct.unpack_from(">b", code, p)[0]); p += 1
            elif op == 17: arg = str(struct.unpack_from(">h", code, p)[0]); p += 2
            elif op == 18: arg = s.r(code[p]); p += 1
            elif op == 132: arg = "%d %d" % (code[p], struct.unpack_from(">b", code, p + 1)[0]); p += 2
            elif op in BR: arg = "->%d" % (at + struct.unpack_from(">h", code, p)[0]); p += 2
            elif op in (200, 201): arg = "->%d" % (at + struct.unpack_from(">i", code, p)[0]); p += 4
            elif op in (185, 186): arg = s.r(struct.unpack_from(">H", code, p)[0]); p += 4
            elif op == 197: arg = s.r(struct.unpack_from(">H", code, p)[0]) + " dims=%d" % code[p + 2]; p += 3
            elif op in U2: i = struct.unpack_from(">H", code, p)[0]; arg = s.r(i) if op in CPREF else str(i); p += 2
            elif op in U1: arg = str(code[p]); p += 1
            out.append("%5d %-15s %s" % (at, nm, arg))
        return out


def main():
    mode, path = sys.argv[1], sys.argv[2]
    if mode == "find":  # dis.py find <jar> <bytes text> [name prefix]: entries whose bytes contain the text
        import zipfile
        z = zipfile.ZipFile(path); needle = sys.argv[3].encode(); pre = sys.argv[4] if len(sys.argv) > 4 else ""
        for n in z.namelist():
            if n.startswith(pre) and n.endswith(".class") and needle in z.read(n): print(n)
        return
    if "!" in path:  # <jar>!<entry>: read straight from the jar (Windows folds r$a / R$a into one file)
        import zipfile
        j, e = path.split("!", 1)
        data = zipfile.ZipFile(j).read(e)
    else:
        data = open(path, "rb").read()
    k = K(data)
    if mode == "pool":
        for i, c in enumerate(k.cp):
            if c and c[0] in ("str", "float", "double", "int", "long", "class", "field", "method", "imethod"):
                print("%4d %-7s %s" % (i, c[0], k.r(i)))
    else:
        want = sys.argv[3] if len(sys.argv) > 3 else None
        for kind, name, desc, code in k.members():
            if kind != "method" or (want and name != want): continue
            print("\n== %s %s  (%d bytes)" % (name, desc, len(code or b"")))
            if code: print("\n".join(k.dis(code)))


main()
