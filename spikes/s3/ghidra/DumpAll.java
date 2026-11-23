// Ghidra headless post-script: dump exports, imports, strings and the decompiled C of every
// function into <outdir>/<program>/ so agents can grep it. Usage (analyzeHeadless):
//   -postScript DumpAll.java <outdir>
// @category CamDeck
import ghidra.app.decompiler.DecompInterface;
import ghidra.app.decompiler.DecompileOptions;
import ghidra.app.decompiler.DecompileResults;
import ghidra.app.script.GhidraScript;
import ghidra.program.model.address.Address;
import ghidra.program.model.data.StringDataInstance;
import ghidra.program.model.listing.Data;
import ghidra.program.model.listing.DataIterator;
import ghidra.program.model.listing.Function;
import ghidra.program.model.listing.FunctionIterator;
import ghidra.program.model.symbol.Reference;
import ghidra.program.model.symbol.Symbol;
import ghidra.program.model.symbol.SymbolIterator;
import ghidra.program.model.symbol.SymbolType;
import java.io.File;
import java.io.PrintWriter;

public class DumpAll extends GhidraScript {
    @Override
    public void run() throws Exception {
        String[] args = getScriptArgs();
        File out = new File(args[0], currentProgram.getName());
        out.mkdirs();

        try (PrintWriter w = new PrintWriter(new File(out, "exports.txt"), "UTF-8")) {
            SymbolIterator it = currentProgram.getSymbolTable().getAllSymbols(true);
            for (Symbol s : it) {
                if (s.isExternalEntryPoint()) {
                    w.println(s.getAddress() + " " + s.getName());
                }
            }
        }
        try (PrintWriter w = new PrintWriter(new File(out, "imports.txt"), "UTF-8")) {
            for (Symbol s : currentProgram.getSymbolTable().getExternalSymbols()) {
                w.println(s.getParentNamespace().getName() + "!" + s.getName());
            }
        }
        try (PrintWriter w = new PrintWriter(new File(out, "strings.txt"), "UTF-8")) {
            DataIterator di = currentProgram.getListing().getDefinedData(true);
            while (di.hasNext() && !monitor.isCancelled()) {
                Data d = di.next();
                if (!d.hasStringValue()) {
                    continue;
                }
                StringDataInstance sdi = StringDataInstance.getStringDataInstance(d);
                String v = sdi.getStringValue();
                if (v == null) {
                    continue;
                }
                StringBuilder refs = new StringBuilder();
                int n = 0;
                for (Reference r : getReferencesTo(d.getAddress())) {
                    Function f = getFunctionContaining(r.getFromAddress());
                    if (f != null && n++ < 6) {
                        refs.append(' ').append(f.getName());
                    }
                }
                w.println(d.getAddress() + "\t" + v.replace("\n", "\\n").replace("\r", "\\r")
                        + "\t<-" + refs);
            }
        }

        DecompInterface dec = new DecompInterface();
        DecompileOptions opt = new DecompileOptions();
        dec.setOptions(opt);
        dec.openProgram(currentProgram);
        try (PrintWriter w = new PrintWriter(new File(out, "decomp.c"), "UTF-8");
                PrintWriter idx = new PrintWriter(new File(out, "functions.txt"), "UTF-8")) {
            FunctionIterator fi = currentProgram.getFunctionManager().getFunctions(true);
            while (fi.hasNext() && !monitor.isCancelled()) {
                Function f = fi.next();
                Address a = f.getEntryPoint();
                idx.println(a + " " + f.getName() + " " + f.getSignature().getPrototypeString()
                        + " callers=" + f.getCallingFunctions(monitor).size());
                DecompileResults r = dec.decompileFunction(f, 60, monitor);
                w.println("// ===== " + a + " " + f.getName());
                if (r != null && r.decompileCompleted()) {
                    w.println(r.getDecompiledFunction().getC());
                } else {
                    w.println("// decompile failed");
                }
            }
        }
        dec.dispose();
        println("DumpAll done: " + out);
    }
}
