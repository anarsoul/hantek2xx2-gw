// What third.v sends to the board when a register is written: the bytes of the input stages, registers 00
// and 01, and the offsets, registers 0a and 0c.

// The input stages. A frame is as Hantek's, bit 7 first, 128 ns a bit, valid at the rising clock, the clock
// low when the select goes up, and goes to a stage after each write of its register. Clock and data go
// only to the stage that is meant.
//
// Until the first write of its register a stage gets SAFE every 131 us, as from first.v, see there: while the
// FPGA has no design these pads float, and the PLL is not locked at once. After it there is no frame
// without a write but one, so nothing moves on these pads during a capture.
//
// Bits 0 and 3 are the coils of a relay, made for pulses of 50 ms, and it is the firmware that ends a pulse.
// If it does not, because it hangs or its write is lost, this does: 95 to 97 periods of 1.05 ms, 100 to
// 102 ms, after the first write with a coil the stage gets its byte once more without them. A coil written
// again and again does not make it longer, and none is sent until a byte without a coil has been
// written. A byte with both of them, which the firmware never sends, goes out with neither.
module stages(input clk, input beats,  // every 65536 clocks
  input [1:0] wrote, input [7:0] word,
  output reg [1:0] sel, output reg [1:0] sck, output reg [1:0] sda);
  initial begin sel = 2'b11; sck = 0; sda = 0; end
  localparam [7:0] SAFE = 8'hf0;       // DC and GND

  reg [12:0] t = 0; reg again = 0;
  always @(posedge clk) begin t <= t + 13'd1; again <= t == 13'd128; end

  // A stage whose byte is to be sent, and the one that is sent now.
  reg [1:0] due = 0;
  reg busy = 0, which = 0; reg [6:0] f = 0; reg [7:0] out = 0;
  wire go = !busy && due != 0;
  wire next = !due[0];

  wire [15:0] bytes;
  genvar n;
  generate for (n = 0; n < 2; n = n + 1) begin : stage
    reg [7:0] value = SAFE; reg written = 0;
    reg [6:0] held = 0;                // periods with a coil, up to 96
    wire over = held[6] && held[5];
    reg was_over = 0;
    wire dry = over || (value[0] && value[3]);
    assign bytes[8 * n +: 8] = {value[7:4], value[3] && !dry, value[2:1], value[0] && !dry};
    always @(posedge clk) begin
      if (wrote[n]) begin value <= word; written <= 1; end
      if (!value[0] && !value[3]) held <= 0;
      else if (beats && !over) held <= held + 7'd1;
      was_over <= over;
      // A write while a frame is on its way makes another one.
      if (wrote[n] || (again && !written) || (over && !was_over)) due[n] <= 1;
      else if (go && next == n) due[n] <= 0;
    end
  end endgenerate

  // 8 bits of 8 clocks, 4 clocks until the select goes up, and 4 before the next frame.
  wire low = busy && !(f[6] && (f[3] || f[2]));
  wire bits = busy && !f[6];
  always @(posedge clk) begin
    if (go) begin busy <= 1; which <= next; f <= 0; out <= next ? bytes[15:8] : bytes[7:0]; end
    else if (busy) begin
      f <= f + 7'd1;
      if (f[2:0] == 7) out <= {out[6:0], 1'b0};
      if (f[6] && f[3]) busy <= 0;
    end
    sel <= ~{low && which, low && !which};
    sck <= {bits && which, bits && !which} & {2{f[2]}};
    sda <= {bits && which, bits && !which} & {2{out[7]}};
  end
endmodule

// The offsets, as Hantek's: a pulse train of 250 MHz / 65536, 3815 Hz, for each channel, low for the value
// plus one clocks and high for the rest. In the middle until the first write.
//
// The pulse train is made as that of trial.v, one LUT between two flip-flops: a number goes through it two
// bits at a time, part k of it k clocks after part 0. The value is taken at the end of a period, so that
// none is made of two values, and has to stand still then: `closing` is high for the last 128 clocks of a
// period, 512 ns, until after that. A write in this time waits for its end. It takes the number from `word`
// then, which stands still for longer, until the next write 1.3 us later.
module offsets(input clk250, input clk, input [1:0] wrote, input [15:0] word, output reg [1:0] pwm);
  initial pwm = 0;
  localparam [15:0] NEAR = 16'hfff5, MIDDLE = 16'h7fff;
  wire [8:0] up, near; assign up[0] = 1'b1; assign near[0] = 1'b1;
  reg [7:0] take = 0; reg [9:0] ends = 0; wire [3:0] ones; reg eighth = 0, last256 = 0, closing = 0;
  genvar k, n;
  generate for (k = 0; k < 8; k = k + 1) begin : count
    reg [1:0] m = 0; reg c = 0, e = 0, is_near = 0;
    if (k >= 4) assign ones[k - 4] = is_near;  // the high byte of NEAR is ff
    if (k == 3) always @(posedge clk250) eighth <= m[1];
    // The carry as a LUT of its own: yosys makes it of two in a row, to share one with is_near.
    wire full; LUT4 #(.INIT(16'h8080)) carries(.A(m[0]), .B(m[1]), .C(up[k]), .D(1'b0), .Z(full));
    always @(posedge clk250) begin
      m <= {m[1] ^ (m[0] & up[k]), m[0] ^ up[k]};
      c <= full;
      is_near <= m == NEAR[2 * k +: 2];
      e <= near[k] && is_near;
    end
    assign up[k + 1] = c; assign near[k + 1] = e;
  end endgenerate
  always @(posedge clk250) begin
    take <= {take[6:0], near[8]};
    ends <= {ends[8:0], near[8]};
    // Part 4 of the count goes to 0 first, 4 clocks after part 0, and the last part of the value is taken
    // 3 clocks later: this is down on `clk` later than that.
    last256 <= &ones;
    closing <= last256 && eighth;
  end

  reg [1:0] closed = 0; always @(posedge clk) closed <= {closed[0], closing};

  generate for (n = 0; n < 2; n = n + 1) begin : channel
    reg waits = 0; reg [15:0] value = MIDDLE;
    always @(posedge clk) begin
      if (wrote[n]) waits <= 1;
      else if (!closed[1]) waits <= 0;
      if (waits && !closed[1]) value <= word;
    end
    wire [8:0] hit; assign hit[0] = 1'b1;
    for (k = 0; k < 8; k = k + 1) begin : part
      reg [1:0] v = MIDDLE[2 * k +: 2]; reg same = 0, h = 0;
      always @(posedge clk250) begin
        if (take[k]) v <= value[2 * k +: 2];
        same <= count[k].m == v;
        h <= hit[k] && same;
      end
      assign hit[k + 1] = h;
    end
    always @(posedge clk250) pwm[n] <= ~ends[9] & (hit[8] | pwm[n]);
  end endgenerate
endmodule
