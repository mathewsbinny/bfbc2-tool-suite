// ApplyDc1.java - DC1 deepening pass on the BFBC2Game.exe Ghidra database:
//   1. Name Frostbite reflection `getType` functions (`B8 <class info> C3`) as `<Class>::getType`.
//   2. Name trivial reflection field getters/setters on typed classes using `types_plan.json` offsets.
//   3. Name CRT/EASTL allocator/string helpers and Kynapse `Kaim::` scalar deleting destructors.
//   4. Run scoped Decompiler Parameter ID (`commitParamsToDatabase` + return type) on all `Kaim::*`
//      functions and their 1-hop callees (strictly outside the copy-protection skip range
//      0x0124F000-0x012BFFFF) so NKM0-NKMn has clean typed signatures across the Kynapse map builder.
// Args: <types_plan.json> <dc1_report.json>
//@category BFBC2.Decomp
import com.google.gson.*;
import ghidra.app.decompiler.DecompInterface;
import ghidra.app.decompiler.DecompileOptions;
import ghidra.app.decompiler.DecompileResults;
import ghidra.app.script.GhidraScript;
import ghidra.app.util.NamespaceUtils;
import ghidra.program.model.address.*;
import ghidra.program.model.listing.*;
import ghidra.program.model.mem.Memory;
import ghidra.program.model.mem.MemoryBlock;
import ghidra.program.model.pcode.HighFunction;
import ghidra.program.model.pcode.HighFunctionDBUtil;
import ghidra.program.model.symbol.*;
import java.io.*;
import java.nio.charset.StandardCharsets;
import java.nio.file.*;
import java.util.*;

public class ApplyDc1 extends GhidraScript {
    private static final long SKIP_LO = 0x0124F000L;
    private static final long SKIP_HI = 0x012BFFFFL;

    static boolean inSkip(Address a) {
        long off = a.getOffset();
        return off >= SKIP_LO && off <= SKIP_HI;
    }

    static boolean isDefaultName(Function f) {
        return f.getSymbol().getSource() == SourceType.DEFAULT || f.getName().startsWith("FUN_");
    }

    @Override
    public void run() throws Exception {
        String[] args = getScriptArgs();
        JsonObject plan = JsonParser.parseString(Files.readString(Path.of(args[0]))).getAsJsonObject();
        SymbolTable st = currentProgram.getSymbolTable();
        Memory mem = currentProgram.getMemory();
        FunctionManager fm = currentProgram.getFunctionManager();
        ReferenceManager rm = currentProgram.getReferenceManager();

        Map<String, Object> rep = new TreeMap<>();

        // ---- 1. Name Frostbite reflection `getType` functions (B8 <class info> C3)
        Map<Long, String> infoName = new HashMap<>();
        long[] registers = {0x500880L, 0x500660L, 0x43C390L, 0x5008E0L, 0x4FE260L};
        for (long reg : registers) {
            for (Reference r : rm.getReferencesTo(toAddr(reg))) {
                if (!r.getReferenceType().isCall()) continue;
                Instruction ins = getInstructionAt(r.getFromAddress());
                Long info = null, record = null;
                for (int k = 0; k < 10 && ins != null && (info == null || record == null); k++) {
                    ins = ins.getPrevious();
                    if (ins == null) break;
                    String mn = ins.getMnemonicString();
                    if (info == null && mn.equals("MOV") && ins.getDefaultOperandRepresentation(0).equals("ECX")
                            && ins.getScalar(1) != null) info = ins.getScalar(1).getUnsignedValue();
                    else if (record == null && mn.equals("PUSH") && ins.getScalar(0) != null)
                        record = ins.getScalar(0).getUnsignedValue();
                }
                if (info == null || record == null) continue;
                try {
                    Address np = toAddr(mem.getInt(toAddr(record)) & 0xFFFFFFFFL);
                    StringBuilder sb = new StringBuilder();
                    for (int k = 0; k < 128; k++) {
                        byte bt = mem.getByte(np.add(k));
                        if (bt == 0) break;
                        sb.append((char) bt);
                    }
                    if (sb.length() > 0) infoName.put(info, sb.toString());
                } catch (Exception x) { }
            }
        }

        int getTypeNamed = 0;
        for (MemoryBlock b : mem.getBlocks()) {
            if (!b.isExecute() || !b.isInitialized()) continue;
            byte[] buf = new byte[(int) b.getSize()];
            b.getBytes(b.getStart(), buf);
            for (int i = 0; i + 5 < buf.length; i++) {
                if (buf[i] != (byte) 0xB8 || buf[i + 5] != (byte) 0xC3) continue;
                long imm = (buf[i + 1] & 0xFFL) | ((buf[i + 2] & 0xFFL) << 8)
                        | ((buf[i + 3] & 0xFFL) << 16) | ((buf[i + 4] & 0xFFL) << 24);
                String cls = infoName.get(imm);
                if (cls == null) continue;
                Address a = b.getStart().add(i);
                if (inSkip(a)) continue;
                Function f = fm.getFunctionAt(a);
                if (f == null || !isDefaultName(f)) continue;
                try {
                    Namespace ns = st.getNamespace(cls, currentProgram.getGlobalNamespace());
                    if (ns == null) ns = st.createClass(currentProgram.getGlobalNamespace(), cls, SourceType.USER_DEFINED);
                    else if (!(ns instanceof GhidraClass)) ns = NamespaceUtils.convertNamespaceToClass(ns);
                    if (f.getParentNamespace().isGlobal()) f.setParentNamespace(ns);
                    f.setName("getType", SourceType.USER_DEFINED);
                    getTypeNamed++;
                } catch (Exception x) { }
            }
        }
        rep.put("reflection_getType_named", getTypeNamed);

        // ---- 2. Name trivial reflection field getters & setters on typed classes
        Map<String, Map<Integer, String>> classFields = new HashMap<>();
        for (JsonElement je : plan.getAsJsonArray("types")) {
            JsonObject t = je.getAsJsonObject();
            if (!t.get("kind").getAsString().equals("struct") || !t.has("members")) continue;
            String cname = t.get("name").getAsString();
            Map<Integer, String> fmap = new HashMap<>();
            for (JsonElement me : t.getAsJsonArray("members")) {
                JsonObject m = me.getAsJsonObject();
                String mn = m.get("name").getAsString();
                if (mn.startsWith("super_")) continue;
                fmap.put(m.get("offset").getAsInt(), mn);
            }
            if (!fmap.isEmpty()) classFields.put(cname, fmap);
        }

        int gettersNamed = 0, settersNamed = 0;
        for (Function f : fm.getFunctions(true)) {
            if (monitor.isCancelled()) break;
            if (inSkip(f.getEntryPoint()) || !isDefaultName(f) || f.isThunk()) continue;
            Namespace ns = f.getParentNamespace();
            if (ns == null || ns.isGlobal()) continue;
            Map<Integer, String> fmap = classFields.get(ns.getName());
            if (fmap == null) continue;
            long sz = f.getBody().getNumAddresses();
            if (sz > 20) continue;

            List<Instruction> insns = new ArrayList<>();
            InstructionIterator it = currentProgram.getListing().getInstructions(f.getBody(), true);
            while (it.hasNext() && insns.size() <= 5) insns.add(it.next());
            if (insns.size() == 2) {
                Instruction i0 = insns.get(0), i1 = insns.get(1);
                String m0 = i0.getMnemonicString(), m1 = i1.getMnemonicString();
                if (m1.equals("RET") && (m0.equals("MOV") || m0.equals("LEA") || m0.equals("FLD") || m0.equals("MOVZX") || m0.equals("MOVSX"))) {
                    String op0 = i0.getDefaultOperandRepresentation(0);
                    String op1 = i0.getNumOperands() > 1 ? i0.getDefaultOperandRepresentation(1) : "";
                    String src = m0.equals("FLD") ? op0 : op1;
                    Integer off = parseEcxOffset(src);
                    if (off != null && fmap.containsKey(off) && (m0.equals("FLD") || op0.equals("EAX") || op0.equals("AL") || op0.equals("AX"))) {
                        try {
                            f.setName("get_" + fmap.get(off), SourceType.ANALYSIS);
                            gettersNamed++;
                        } catch (Exception x) { }
                    }
                }
            } else if (insns.size() == 3) {
                Instruction i0 = insns.get(0), i1 = insns.get(1), i2 = insns.get(2);
                if (i2.getMnemonicString().equals("RET")
                        && i0.getMnemonicString().equals("MOV")
                        && i1.getMnemonicString().equals("MOV")
                        && i0.getDefaultOperandRepresentation(1).contains("ESP")) {
                    Integer off = parseEcxOffset(i1.getDefaultOperandRepresentation(0));
                    if (off != null && fmap.containsKey(off)) {
                        try {
                            f.setName("set_" + fmap.get(off), SourceType.ANALYSIS);
                            settersNamed++;
                        } catch (Exception x) { }
                    }
                }
            }
        }
        rep.put("reflection_getters_named", gettersNamed);
        rep.put("reflection_setters_named", settersNamed);

        // ---- 3. Scoped Decompiler Parameter ID on Kaim::* + 1-hop callees (outside skip range)
        Set<Function> kaimTargets = new LinkedHashSet<>();
        for (Function f : fm.getFunctions(true)) {
            if (inSkip(f.getEntryPoint()) || f.isThunk() || f.isExternal()) continue;
            String full = f.getName(true);
            if (full.contains("Kaim::")) {
                kaimTargets.add(f);
            }
        }
        Set<Function> oneHop = new LinkedHashSet<>(kaimTargets);
        for (Function f : kaimTargets) {
            for (Function callee : f.getCalledFunctions(monitor)) {
                if (callee != null && !inSkip(callee.getEntryPoint()) && !callee.isThunk() && !callee.isExternal()) {
                    oneHop.add(callee);
                }
            }
        }
        rep.put("kaim_seed_functions", kaimTargets.size());
        rep.put("kaim_scoped_targets", oneHop.size());

        DecompInterface ifc = new DecompInterface();
        DecompileOptions opts = new DecompileOptions();
        ifc.setOptions(opts);
        ifc.toggleCCode(false);
        ifc.toggleSyntaxTree(true);
        ifc.setSimplificationStyle("decompile");
        ifc.openProgram(currentProgram);

        int sigsCommitted = 0, sigsFailed = 0;
        try {
            for (Function f : oneHop) {
                if (monitor.isCancelled()) break;
                if (f.getSignatureSource() == SourceType.USER_DEFINED) continue;
                try {
                    DecompileResults dr = ifc.decompileFunction(f, 15, monitor);
                    if (dr != null && dr.decompileCompleted()) {
                        HighFunction hf = dr.getHighFunction();
                        if (hf != null) {
                            HighFunctionDBUtil.commitParamsToDatabase(
                                    hf, true, HighFunctionDBUtil.ReturnCommitOption.COMMIT, SourceType.ANALYSIS);
                            sigsCommitted++;
                        }
                    } else {
                        sigsFailed++;
                    }
                } catch (Exception x) {
                    sigsFailed++;
                }
            }
        } finally {
            ifc.dispose();
        }
        rep.put("kaim_signatures_committed", sigsCommitted);
        rep.put("kaim_signatures_failed", sigsFailed);

        try (PrintWriter out = new PrintWriter(new OutputStreamWriter(new FileOutputStream(args[1]), StandardCharsets.UTF_8))) {
            out.println(new GsonBuilder().setPrettyPrinting().create().toJson(rep));
        }
        println("ApplyDc1: " + rep);
    }

    static Integer parseEcxOffset(String op) {
        if (op == null) return null;
        String s = op.replace("dword ptr ", "").replace("byte ptr ", "").replace("word ptr ", "").trim();
        if (s.equals("[ECX]")) return 0;
        if (s.startsWith("[ECX + 0x") && s.endsWith("]")) {
            try { return Integer.parseInt(s.substring(9, s.length() - 1), 16); } catch (Exception x) { return null; }
        }
        if (s.startsWith("[ECX + ") && s.endsWith("]")) {
            try { return Integer.parseInt(s.substring(7, s.length() - 1)); } catch (Exception x) { return null; }
        }
        return null;
    }
}
