// List the references to each address given.
// Usage: -postScript Refs.java <output-file> <address> [<address> ...]  (addresses never committed)
import ghidra.app.script.GhidraScript;
import ghidra.program.model.listing.*;
import ghidra.program.model.symbol.*;
import java.io.*;
public class Refs extends GhidraScript {
  public void run() throws Exception {
    String[] args = getScriptArgs();
    PrintWriter w = new PrintWriter(new FileWriter(args[0]));
    for (int k = 1; k < args.length; k++) {
      w.println("== refs to " + args[k]);
      for (Reference r : getReferencesTo(toAddr(args[k]))) {
        Function f = getFunctionContaining(r.getFromAddress());
        w.println("  " + r.getFromAddress() + " " + r.getReferenceType()
            + " in " + (f == null ? "?" : f.getName()));
      }
    }
    w.close();
  }
}
