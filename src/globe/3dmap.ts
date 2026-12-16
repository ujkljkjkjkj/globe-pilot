// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) Mullvad VPN AB. From the Mullvad VPN app (mullvadvpn-app,
// desktop/packages/mullvad-vpn/src/renderer/lib/3dmap.ts), licensed GPL-3.0-or-later.
// Changed for Globe Pilot: city dots, dragging, zoom, inertia, screen projection and colour
// palettes (first in the Globe Pilot prototype, 2026); moved into Globe Pilot, logging
// switched to the console, and groups of cities drawn as solid discs on 2026-12-16.

import { mat4, vec4 } from 'gl-matrix';

const log = { error: (message: string) => console.error(message) };

type ColorRgba = [number, number, number, number];
type ColorRgb = [number, number, number];

export interface MapData {
  landContourIndices: ArrayBuffer;
  landPositions: ArrayBuffer;
  landTriangleIndices: ArrayBuffer;
  oceanIndices: ArrayBuffer;
  oceanPositions: ArrayBuffer;
}

interface IndexBuffer {
  indexBuffer: WebGLBuffer;
  length: number;
}

interface ProgramInfo {
  program: WebGLProgram;
  attribLocations: {
    vertexPosition: GLint;
    vertexColor?: GLint;
  };
  uniformLocations: {
    color?: WebGLUniformLocation;
    projectionMatrix: WebGLUniformLocation;
    modelViewMatrix: WebGLUniformLocation;
  };
}

interface ZoomAnimation {
  endTime: number;
  compute(now: number): [number, number];
}

export enum ConnectionState {
  disconnected,
  connected,
  noMarker,
}

// Color of "space" as seen in the corners when zooming out
const spaceColor: ColorRgba = [10 / 255, 25 / 255, 35 / 255, 1];
// Color values for various components of the map.
const landColor: ColorRgba = [0.16, 0.302, 0.45, 1.0];
const oceanColor: ColorRgba = [0.098, 0.18, 0.271, 1.0];
// The color of borders between geographical entities
const contourColor: ColorRgba = oceanColor;

// The green color of the location marker when in the secured state
const locationMarkerSecureColor: ColorRgb = [0.267, 0.678, 0.302];
// The red color of the location marken when in the unsecured state
const locationMarkerUnsecureColor: ColorRgb = [0.89, 0.251, 0.224];

// The vertical angle in degrees that the camera sees. A fairly narrow angle makes the whole globe
// look natural (little "fish-eye" distortion) when it is fully in view.
const angleOfView = 38;

// Zoom is distance from earths center. 1.0 is at the surface.
// The closest the user can zoom in.
const minZoom = 1.12;
// At the overview zoom the globe's diameter fills this fraction of the view's shortest side.
const overviewFill = 0.82;
// How much further out than the overview the user may zoom.
const maxZoomOverOverview = 1.35;

// Animations longer than this time will use the out-in zoom animation.
// Shorter animations will use the direct animation.
const zoomAnimationStyleTimeBreakpoint = 1.7;
// When animating with the out-in zoom animation, set the middle
// zoom point to this times the max start or end zoom levels.
const animationZoomoutFactor = 1.5;

// The min and max time an animation to a new location can take.
const animationMinTime = 1.3;
const animationMaxTime = 2.5;

// Light inertia after a drag: higher damping stops the spin sooner.
const inertiaDamping = 3.5;
// Inertia below this speed (degrees per second) is stopped.
const minInertiaSpeed = 0.5;
// The camera never looks further north or south than this latitude.
const maxCameraLatitude = 75;
// How quickly the zoom follows the scroll wheel (higher is snappier).
const zoomSmoothing = 12;
// The on-screen diameter in CSS pixels of the "you are here" marker.
const locationMarkerSizePx = 30;

// A geographical latitude, longitude coordinate in *degrees*.
// This class is also being abused as a 2D vector in some parts of the code.
export interface Coordinate {
  latitude: number;
  longitude: number;
}

class Vector {
  public constructor(
    public x: number,
    public y: number,
  ) {}

  public static fromCoordinate(coordinate: Coordinate): Vector {
    return new Vector(coordinate.latitude, coordinate.longitude);
  }

  public toCoordinate() {
    return { latitude: this.x, longitude: this.y };
  }

  public length() {
    return Math.sqrt(this.x * this.x + this.y * this.y);
  }

  public scale(r: number) {
    return new Vector(this.x * r, this.y * r);
  }

  public add(other: Vector) {
    return new Vector(this.x + other.x, this.y + other.y);
  }
}

// Class for drawing earth.
class Globe {
  private static vsSource = `
    attribute vec3 aVertexPosition;

    uniform vec4 uColor;
    uniform mat4 uModelViewMatrix;
    uniform mat4 uProjectionMatrix;

    varying lowp vec4 vColor;

    void main(void) {
      gl_Position = uProjectionMatrix * uModelViewMatrix * vec4(aVertexPosition, 1.0);
      vColor = uColor;
    }
  `;

  private static fsSource = `
    varying lowp vec4 vColor;

    void main(void) {
      gl_FragColor = vColor;
    }
  `;

  private landVertexBuffer: WebGLBuffer;
  private landContourIndexBuffer: IndexBuffer;
  private landTriangleIndexBuffer: IndexBuffer;
  private oceanVertexBuffer: WebGLBuffer;
  private oceanIndexBuffer: IndexBuffer;

  private programInfo: ProgramInfo;

  public constructor(
    private gl: WebGL2RenderingContext,
    data: MapData,
  ) {
    this.landVertexBuffer = initArrayBuffer(gl, data.landPositions);
    this.oceanVertexBuffer = initArrayBuffer(gl, data.oceanPositions);

    this.landContourIndexBuffer = initIndexBuffer(gl, data.landContourIndices);
    this.landTriangleIndexBuffer = initIndexBuffer(gl, data.landTriangleIndices);
    this.oceanIndexBuffer = initIndexBuffer(gl, data.oceanIndices);

    const shaderProgram = initShaderProgram(gl, Globe.vsSource, Globe.fsSource);
    this.programInfo = {
      program: shaderProgram,
      attribLocations: {
        vertexPosition: gl.getAttribLocation(shaderProgram, 'aVertexPosition'),
      },
      uniformLocations: {
        color: gl.getUniformLocation(shaderProgram, 'uColor')!,
        projectionMatrix: gl.getUniformLocation(shaderProgram, 'uProjectionMatrix')!,
        modelViewMatrix: gl.getUniformLocation(shaderProgram, 'uModelViewMatrix')!,
      },
    };
  }

  public draw(
    projectionMatrix: mat4,
    viewMatrix: mat4,
    colors: { land: ColorRgba; ocean: ColorRgba; contour: ColorRgba },
  ) {
    const globeViewMatrix = mat4.clone(viewMatrix);

    this.gl.useProgram(this.programInfo.program);

    // Draw country contour lines
    drawBufferElements(
      this.gl,
      this.programInfo,
      projectionMatrix,
      globeViewMatrix,
      this.landVertexBuffer,
      this.landContourIndexBuffer,
      colors.contour,
      this.gl.LINE_STRIP,
    );

    // We scale down to render the land triangles behind/under the country contour lines.
    mat4.scale(
      globeViewMatrix, // destination matrix
      globeViewMatrix, // matrix to scale
      [0.99999, 0.99999, 0.99999], // amount to scale
    );

    // Draw land triangles.
    drawBufferElements(
      this.gl,
      this.programInfo,
      projectionMatrix,
      globeViewMatrix,
      this.landVertexBuffer,
      this.landTriangleIndexBuffer,
      colors.land,
      this.gl.TRIANGLES,
    );

    // Draw the ocean as a sphere just beneath the land.
    drawBufferElements(
      this.gl,
      this.programInfo,
      projectionMatrix,
      globeViewMatrix,
      this.oceanVertexBuffer,
      this.oceanIndexBuffer,
      colors.ocean,
      this.gl.TRIANGLES,
    );
  }
}

// Class for rendering a location marker on a given coordinate on the globe.
class LocationMarker {
  private static vsSource = `
    attribute vec3 aVertexPosition;
    attribute vec4 aVertexColor;

    uniform mat4 uModelViewMatrix;
    uniform mat4 uProjectionMatrix;

    varying lowp vec4 vColor;

    void main(void) {
        gl_Position = uProjectionMatrix * uModelViewMatrix * vec4(aVertexPosition, 1.0);
        vColor = aVertexColor;
    }
    `;

  private static fsSource = `
    varying lowp vec4 vColor;

    void main(void) {
        gl_FragColor = vColor;
    }
  `;

  private programInfo: ProgramInfo;
  private ringPositionCount: Array<number>;
  private positionBuffer: WebGLBuffer;
  private colorBuffer: WebGLBuffer;

  public constructor(
    private gl: WebGL2RenderingContext,
    color: ColorRgb,
  ) {
    const white: ColorRgb = [1.0, 1.0, 1.0];
    const black: ColorRgb = [0.0, 0.0, 0.0];
    const rings = [
      circleFanVertices(32, 0.5, [0.0, 0.0, 0.0], [...color, 0.4], [...color, 0.4]), // Semi-transparent outer
      circleFanVertices(16, 0.28, [0.0, -0.05, 0.00001], [...black, 0.55], [...black, 0.0]), // shadow
      circleFanVertices(32, 0.185, [0.0, 0.0, 0.00002], [...white, 1.0], [...white, 1.0]), // white ring
      circleFanVertices(32, 0.15, [0.0, 0.0, 0.00003], [...color, 1.0], [...color, 1.0]), // Center colored circle
    ];

    const positionArrayBuffer = new Float32Array(rings.map((r) => r.positions).flat());
    const colorArrayBuffer = new Float32Array(rings.map((r) => r.colors).flat());
    this.ringPositionCount = rings.map((r) => r.positions.length);
    this.positionBuffer = initArrayBuffer(gl, positionArrayBuffer.buffer);
    this.colorBuffer = initArrayBuffer(gl, colorArrayBuffer.buffer);

    const shaderProgram = initShaderProgram(gl, LocationMarker.vsSource, LocationMarker.fsSource);
    this.programInfo = {
      program: shaderProgram,
      attribLocations: {
        vertexPosition: gl.getAttribLocation(shaderProgram, 'aVertexPosition'),
        vertexColor: gl.getAttribLocation(shaderProgram, 'aVertexColor'),
      },
      uniformLocations: {
        projectionMatrix: gl.getUniformLocation(shaderProgram, 'uProjectionMatrix')!,
        modelViewMatrix: gl.getUniformLocation(shaderProgram, 'uModelViewMatrix')!,
      },
    };
  }

  public draw(projectionMatrix: mat4, viewMatrix: mat4, coordinate: Coordinate, size: number) {
    const modelViewMatrix = mat4.clone(viewMatrix);

    this.gl.useProgram(this.programInfo.program);

    const [theta, phi] = coordinates2thetaphi(coordinate);
    mat4.rotateY(modelViewMatrix, modelViewMatrix, theta);
    mat4.rotateX(modelViewMatrix, modelViewMatrix, -phi);

    mat4.scale(modelViewMatrix, modelViewMatrix, [size, size, 1.0]);
    mat4.translate(modelViewMatrix, modelViewMatrix, [0.0, 0.0, 1.0001]);

    {
      this.gl.bindBuffer(this.gl.ARRAY_BUFFER, this.positionBuffer);
      this.gl.vertexAttribPointer(
        this.programInfo.attribLocations.vertexPosition,
        3, // num components
        this.gl.FLOAT, // type
        false, // normalize
        0, // stride
        0, // offset
      );
      this.gl.enableVertexAttribArray(this.programInfo.attribLocations.vertexPosition);
    }
    {
      this.gl.bindBuffer(this.gl.ARRAY_BUFFER, this.colorBuffer);
      this.gl.vertexAttribPointer(
        this.programInfo.attribLocations.vertexColor!,
        4, // num components
        this.gl.FLOAT, // type
        false, // normalize
        0, // stride
        0, // offset
      );
      this.gl.enableVertexAttribArray(this.programInfo.attribLocations.vertexColor!);
    }

    // Set the shader uniforms
    this.gl.uniformMatrix4fv(
      this.programInfo.uniformLocations.projectionMatrix,
      false,
      projectionMatrix,
    );
    this.gl.uniformMatrix4fv(
      this.programInfo.uniformLocations.modelViewMatrix,
      false,
      modelViewMatrix,
    );

    let offset = 0;
    for (let i = 0; i < this.ringPositionCount.length; i++) {
      const numVertices = this.ringPositionCount[i] / 3;
      this.gl.drawArrays(this.gl.TRIANGLE_FAN, offset, numVertices);
      offset += numVertices;
    }
  }
}

// A glowing dot on the globe, e.g. a server city or a group of nearby cities.
export interface GlobeDot {
  coordinate: Coordinate;
  // RGBA, 0-1.
  color: ColorRgba;
  // Diameter in CSS pixels, including the glow.
  size: number;
  // A group of cities: drawn as a solid disc, so its count can be written on it.
  group?: boolean;
}

// Floats per dot in the vertex buffer: position (3), color (4), size (1).
const dotStride = 8;

// Class for rendering many glowing dots in one draw call. Dots on the far side of the globe are
// hidden, and dots fade out towards the globe's edge.
class CityDots {
  private static vsSource = `
    attribute vec3 aPosition;
    attribute vec4 aColor;
    attribute float aSize;

    uniform mat4 uModelViewMatrix;
    uniform mat4 uProjectionMatrix;
    uniform float uPixelRatio;

    varying lowp vec4 vColor;
    varying lowp float vFade;
    varying lowp float vGroup;

    void main(void) {
      vec4 viewPosition = uModelViewMatrix * vec4(aPosition * 1.003, 1.0);
      vec3 normal = normalize((uModelViewMatrix * vec4(aPosition, 0.0)).xyz);
      float facing = dot(normal, normalize(-viewPosition.xyz));

      vColor = aColor;
      // Groups come with a negative size.
      vGroup = aSize < 0.0 ? 1.0 : 0.0;
      // Towards the edge dots fade out (groups sooner, as they are bigger) and shrink a little,
      // like everything else on the curved surface, so they don't pile up there.
      vFade = mix(smoothstep(0.0, 0.25, facing), smoothstep(0.08, 0.4, facing), vGroup);
      float shrink = mix(0.55, 1.0, smoothstep(0.0, 0.5, facing));
      gl_PointSize = abs(aSize) * shrink * uPixelRatio;
      // Dots on the far side of the globe are moved outside of the view so they're never drawn.
      gl_Position = facing > 0.0 ? uProjectionMatrix * viewPosition : vec4(2.0, 2.0, 2.0, 1.0);
    }
  `;

  private static fsSource = `
    precision mediump float;

    varying lowp vec4 vColor;
    varying lowp float vFade;
    varying lowp float vGroup;

    void main(void) {
      float distance = length(gl_PointCoord - vec2(0.5)) * 2.0;
      if (distance > 1.0) {
        discard;
      }
      // A group's core is a large disc that its count is written on.
      float edge = mix(0.24, 0.6, vGroup);
      float core = 1.0 - smoothstep(edge, edge + 0.08, distance);
      float glow = 1.0 - smoothstep(0.0, 1.0, distance);
      float alpha = max(core, glow * glow * 0.7);
      vec3 color = mix(vColor.rgb, vec3(1.0), core * mix(0.3, 0.12, vGroup));
      gl_FragColor = vec4(color, alpha * vColor.a * vFade);
    }
  `;

  private program: WebGLProgram;
  private buffer: WebGLBuffer;
  private count = 0;
  private locations: {
    position: GLint;
    color: GLint;
    size: GLint;
    projectionMatrix: WebGLUniformLocation;
    modelViewMatrix: WebGLUniformLocation;
    pixelRatio: WebGLUniformLocation;
  };

  public constructor(private gl: WebGL2RenderingContext) {
    this.program = initShaderProgram(gl, CityDots.vsSource, CityDots.fsSource);
    this.buffer = gl.createBuffer()!;
    this.locations = {
      position: gl.getAttribLocation(this.program, 'aPosition'),
      color: gl.getAttribLocation(this.program, 'aColor'),
      size: gl.getAttribLocation(this.program, 'aSize'),
      projectionMatrix: gl.getUniformLocation(this.program, 'uProjectionMatrix')!,
      modelViewMatrix: gl.getUniformLocation(this.program, 'uModelViewMatrix')!,
      pixelRatio: gl.getUniformLocation(this.program, 'uPixelRatio')!,
    };
  }

  public setDots(dots: ReadonlyArray<GlobeDot>) {
    const data = new Float32Array(dots.length * dotStride);
    dots.forEach((dot, i) => {
      const offset = i * dotStride;
      data.set(coordinateToPoint(dot.coordinate), offset);
      data.set(dot.color, offset + 3);
      data[offset + 7] = dot.group ? -dot.size : dot.size;
    });

    this.gl.bindBuffer(this.gl.ARRAY_BUFFER, this.buffer);
    this.gl.bufferData(this.gl.ARRAY_BUFFER, data, this.gl.DYNAMIC_DRAW);
    this.count = dots.length;
  }

  public draw(projectionMatrix: mat4, viewMatrix: mat4, pixelRatio: number) {
    if (this.count === 0) {
      return;
    }

    const gl = this.gl;
    const bytesPerFloat = 4;
    const stride = dotStride * bytesPerFloat;

    gl.useProgram(this.program);
    gl.bindBuffer(gl.ARRAY_BUFFER, this.buffer);
    gl.vertexAttribPointer(this.locations.position, 3, gl.FLOAT, false, stride, 0);
    gl.enableVertexAttribArray(this.locations.position);
    gl.vertexAttribPointer(this.locations.color, 4, gl.FLOAT, false, stride, 3 * bytesPerFloat);
    gl.enableVertexAttribArray(this.locations.color);
    gl.vertexAttribPointer(this.locations.size, 1, gl.FLOAT, false, stride, 7 * bytesPerFloat);
    gl.enableVertexAttribArray(this.locations.size);

    gl.uniformMatrix4fv(this.locations.projectionMatrix, false, projectionMatrix);
    gl.uniformMatrix4fv(this.locations.modelViewMatrix, false, viewMatrix);
    gl.uniform1f(this.locations.pixelRatio, pixelRatio);

    // The dots hide themselves on the far side, so depth testing isn't needed. It would otherwise
    // cut dots near the globe's edge in half. Additive blending makes them glow.
    gl.disable(gl.DEPTH_TEST);
    gl.blendFunc(gl.SRC_ALPHA, gl.ONE);
    gl.drawArrays(gl.POINTS, 0, this.count);
    gl.blendFunc(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA);
    gl.enable(gl.DEPTH_TEST);

    // Leave no attribute arrays enabled that the other programs don't set up.
    gl.disableVertexAttribArray(this.locations.color);
    gl.disableVertexAttribArray(this.locations.size);
  }
}

// Class for computing a smooth linear interpolation from `start` along `path`.
// Starting at time `startTime` (usually now() at the time of creating an instance),
// and animating for `duration` seconds
class SmoothLerp {
  public constructor(
    private start: Vector,
    private path: Vector,
    private startTime: number,
    private duration: number,
  ) {}

  // Computes and returns the position as well as the smoothened transition
  // ratio of this lerp operation.
  public compute(now: number): [Vector, number] {
    const animationRatio = Math.min(Math.max((now - this.startTime) / this.duration, 0.0), 1.0);
    const smoothAnimationRatio = smoothTransition(animationRatio);
    const position = this.start.add(this.path.scale(smoothAnimationRatio));
    return [position, smoothAnimationRatio];
  }
}

// Zooms from startZoom to endZoom via a midpoint that is `animationZoomoutFactor` times higer up
// than max(startZoom, endZoom).
class SmoothZoomOutIn implements ZoomAnimation {
  private middleZoom: number;

  public constructor(
    private startZoom: number,
    private endZoom: number,
    private startTime: number,
    private duration: number,
    maxZoomout: number,
  ) {
    this.middleZoom = Math.max(
      Math.min(Math.max(startZoom, endZoom) * animationZoomoutFactor, maxZoomout),
      Math.max(startZoom, endZoom),
    );
  }

  get endTime(): number {
    return this.startTime + this.duration;
  }

  public compute(now: number): [number, number] {
    const animationRatio = Math.min(Math.max((now - this.startTime) / this.duration, 0.0), 1.0);
    // Linear animation ratio 0-1. 0.0-0.5 means zooming out and 0.5-1.0 means zooming in
    if (animationRatio <= 0.5) {
      const smoothAnimationRatio = smoothTransition(animationRatio * 2);
      return [
        this.startZoom + smoothAnimationRatio * (this.middleZoom - this.startZoom),
        animationRatio,
      ];
    } else {
      const smoothAnimationRatio = smoothTransition((animationRatio - 0.5) * 2);
      return [
        this.middleZoom - smoothAnimationRatio * (this.middleZoom - this.endZoom),
        animationRatio,
      ];
    }
  }
}

// Zooms from startZoom to endZoom directly in a smooth manner.
class SmoothZoomDirect implements ZoomAnimation {
  public constructor(
    private startZoom: number,
    private endZoom: number,
    private startTime: number,
    private duration: number,
  ) {}

  get endTime(): number {
    return this.startTime + this.duration;
  }

  public compute(now: number): [number, number] {
    const animationRatio = Math.min(Math.max((now - this.startTime) / this.duration, 0.0), 1.0);
    const smoothAnimationRatio = smoothTransition(animationRatio);
    return [
      this.startZoom + smoothAnimationRatio * (this.endZoom - this.startZoom),
      animationRatio,
    ];
  }
}

// Where a point on the globe ends up on screen, in CSS pixels relative to the canvas.
export interface ScreenPoint {
  x: number;
  y: number;
  // 1 when the point faces the camera straight on, 0 at the globe's edge and below 0 on the far
  // side of the globe.
  facing: number;
}

export default class GlMap {
  private projectionMatrix: mat4;
  private viewMatrix: mat4;
  private globe: Globe;
  private locationMarkerSecure: LocationMarker;
  private locationMarkerUnsecure: LocationMarker;
  private cityDots: CityDots;

  // The globe's colors. Changed with `setPalette` to follow the app's theme.
  private colors = {
    space: spaceColor,
    land: landColor,
    ocean: oceanColor,
    contour: contourColor,
  };

  // Current state of the map positioning. `coordinate` is the point the camera looks straight at.
  private coordinate: Coordinate;
  private zoom: number;
  // The zoom level that `zoom` smoothly moves towards when not animating, e.g. after scrolling.
  private targetZoom: number;
  private connectionState: ConnectionState;

  // Where the location marker is drawn.
  private targetCoordinate: Coordinate;

  // Current ongoing animations. Empty arrays when no animation in progress.
  private animations: Array<SmoothLerp>;
  private zoomAnimations: Array<ZoomAnimation>;

  // Spin left after a drag, in degrees per second.
  private velocity = { latitude: 0, longitude: 0 };
  // Slow automatic spin in degrees of longitude per second. 0 when off.
  private idleSpinSpeed = 0;
  private dragging = false;
  private lastDrawTime?: number;

  public constructor(
    private gl: WebGL2RenderingContext,
    data: MapData,
    startCoordinate: Coordinate,
    connectionState: ConnectionState,
    private animationEndListener?: () => void,
  ) {
    initGlOptions(gl);
    this.globe = new Globe(gl, data);
    this.locationMarkerSecure = new LocationMarker(gl, locationMarkerSecureColor);
    this.locationMarkerUnsecure = new LocationMarker(gl, locationMarkerUnsecureColor);
    this.cityDots = new CityDots(gl);

    this.coordinate = clampCameraCoordinate(startCoordinate);
    this.zoom = this.overviewZoom();
    this.targetZoom = this.zoom;
    this.projectionMatrix = getProjectionMatrix(gl, this.zoom);
    this.connectionState = connectionState;

    this.targetCoordinate = startCoordinate;

    this.animations = [];
    this.zoomAnimations = [];
    this.viewMatrix = this.computeViewMatrix();
  }

  public updateViewport() {
    const wasOverview = Math.abs(this.targetZoom - this.overviewZoom()) < 0.01;

    this.gl.viewport(0, 0, this.gl.drawingBufferWidth, this.gl.drawingBufferHeight);

    // Keep showing the whole globe if that's what was shown before the resize.
    if (wasOverview && this.zoomAnimations.length === 0) {
      this.zoom = this.overviewZoom();
      this.targetZoom = this.zoom;
    } else {
      this.targetZoom = this.clampZoom(this.targetZoom);
    }

    // The window can be resized, so the aspect ratio of the projection must follow.
    this.projectionMatrix = getProjectionMatrix(this.gl, this.zoom);
  }

  // Move the location marker to `newCoordinate` (with state `connectionState`). The camera is not
  // moved: use `flyTo` for that.
  public setLocation(newCoordinate: Coordinate, connectionState: ConnectionState) {
    this.connectionState = connectionState;
    this.targetCoordinate = newCoordinate;
  }

  // Replaces the glowing dots drawn on the globe.
  public setDots(dots: ReadonlyArray<GlobeDot>) {
    this.cityDots.setDots(dots);
  }

  // Sets the globe's colors (0-255 RGB). The country borders use the ocean color, as before.
  public setPalette(palette: {
    space: [number, number, number];
    ocean: [number, number, number];
    land: [number, number, number];
  }) {
    const toGl = ([r, g, b]: [number, number, number]): ColorRgba => [r / 255, g / 255, b / 255, 1];
    this.colors = {
      space: toGl(palette.space),
      land: toGl(palette.land),
      ocean: toGl(palette.ocean),
      contour: toGl(palette.ocean),
    };
  }

  // Moves the camera to look at `coordinate`, optionally changing the zoom. Animates if `animate`
  // is true, otherwise jumps straight there.
  public flyTo(coordinate: Coordinate, zoom: number | undefined, now: number, animate: boolean) {
    const destination = clampCameraCoordinate(coordinate);
    const endZoom = this.clampZoom(zoom ?? this.targetZoom);
    this.velocity = { latitude: 0, longitude: 0 };

    if (!animate) {
      this.animations = [];
      this.zoomAnimations = [];
      this.coordinate = destination;
      this.zoom = endZoom;
      this.targetZoom = endZoom;
      return;
    }

    const path = shortestPath(
      Vector.fromCoordinate(this.coordinate),
      Vector.fromCoordinate(destination),
    );

    // Compute animation time as a function of movement distance. Clamp the
    // duration range between animationMinTime and animationMaxTime
    const duration = Math.min(Math.max(path.length() / 20, animationMinTime), animationMaxTime);

    // Start from where the camera is right now, wherever an earlier animation had brought it.
    this.animations = [new SmoothLerp(Vector.fromCoordinate(this.coordinate), path, now, duration)];
    this.zoomAnimations =
      duration > zoomAnimationStyleTimeBreakpoint && endZoom < this.overviewZoom()
        ? [new SmoothZoomOutIn(this.zoom, endZoom, now, duration, this.overviewZoom())]
        : [new SmoothZoomDirect(this.zoom, endZoom, now, duration)];
    this.targetZoom = endZoom;
  }

  // Call when the user presses down on the globe. Stops any movement.
  public beginDrag() {
    this.stopMotion();
    this.dragging = true;
  }

  // Rotates the globe as if the user dragged its surface `dx` and `dy` CSS pixels.
  public dragBy(dx: number, dy: number) {
    const degreesPerPixel = (this.worldUnitsPerPixel() * 180) / Math.PI;
    const latitudeScale = Math.max(Math.cos((this.coordinate.latitude * Math.PI) / 180), 0.5);

    this.coordinate = clampCameraCoordinate({
      latitude: this.coordinate.latitude + dy * degreesPerPixel,
      longitude: this.coordinate.longitude - (dx * degreesPerPixel) / latitudeScale,
    });
  }

  // Call when the user lets go. `vx` and `vy` is the pointer speed in CSS pixels per second,
  // which keeps the globe spinning for a moment (light inertia).
  public endDrag(vx: number, vy: number, inertia: boolean) {
    this.dragging = false;
    if (!inertia) {
      return;
    }

    const degreesPerPixel = (this.worldUnitsPerPixel() * 180) / Math.PI;
    const latitudeScale = Math.max(Math.cos((this.coordinate.latitude * Math.PI) / 180), 0.5);
    this.velocity = {
      latitude: vy * degreesPerPixel,
      longitude: (-vx * degreesPerPixel) / latitudeScale,
    };
  }

  // Zooms in (negative steps) or out (positive steps). One step is roughly one mouse wheel notch.
  public zoomBy(steps: number) {
    if (this.zoomAnimations.length > 0) {
      // Take over from an ongoing fly animation at the current zoom.
      this.zoomAnimations = [];
      this.targetZoom = this.zoom;
    }
    // Zoom in steps relative to the distance from the surface so zooming feels even at all levels.
    const height = Math.max(this.targetZoom - 1, 0.0001);
    this.targetZoom = this.clampZoom(1 + height * Math.exp(steps * 0.18));
  }

  // Turns the slow automatic spin on or off.
  public setIdleSpin(enabled: boolean) {
    this.idleSpinSpeed = enabled ? 2.5 : 0;
  }

  // Stops all camera movement immediately, keeping the current position.
  public stopMotion() {
    this.animations = [];
    if (this.zoomAnimations.length > 0) {
      this.zoomAnimations = [];
      this.targetZoom = this.zoom;
    }
    this.velocity = { latitude: 0, longitude: 0 };
  }

  public getZoom(): number {
    return this.zoom;
  }

  // The point the camera is looking at.
  public getCoordinate(): Coordinate {
    return { ...this.coordinate };
  }

  public getTargetZoom(): number {
    return this.targetZoom;
  }

  public getMinZoom(): number {
    return minZoom;
  }

  // The zoom level where the whole globe is in view.
  public overviewZoom(): number {
    const canvas = this.gl.canvas as HTMLCanvasElement;
    const aspect = canvas.clientWidth / Math.max(canvas.clientHeight, 1);
    const halfVertical = (angleOfView / 360) * Math.PI;
    const halfHorizontal = Math.atan(Math.tan(halfVertical) * aspect);
    const halfAngle = Math.min(halfVertical, halfHorizontal);
    // The globe's angular radius as seen from distance d is asin(1 / d).
    return 1 / Math.sin(halfAngle * overviewFill);
  }

  // The length on the globe's surface (radius 1) that one CSS pixel covers in the middle of the
  // view. Also the angle in radians that one pixel covers.
  public worldUnitsPerPixel(): number {
    const canvas = this.gl.canvas as HTMLCanvasElement;
    const halfVertical = (angleOfView / 360) * Math.PI;
    const visibleHeight = 2 * Math.max(this.zoom - 1, 0.0001) * Math.tan(halfVertical);
    return visibleHeight / Math.max(canvas.clientHeight, 1);
  }

  // Where `coordinate` is on screen right now, in CSS pixels relative to the canvas.
  public projectToScreen(coordinate: Coordinate): ScreenPoint {
    const canvas = this.gl.canvas as HTMLCanvasElement;
    const [px, py, pz] = coordinateToPoint(coordinate);

    const viewPosition = vec4.transformMat4(vec4.create(), [px, py, pz, 1], this.viewMatrix);
    const normal = vec4.transformMat4(vec4.create(), [px, py, pz, 0], this.viewMatrix);
    const clip = vec4.transformMat4(vec4.create(), viewPosition, this.projectionMatrix);

    const viewLength = Math.hypot(viewPosition[0], viewPosition[1], viewPosition[2]);
    const normalLength = Math.hypot(normal[0], normal[1], normal[2]);
    const facing =
      -(normal[0] * viewPosition[0] + normal[1] * viewPosition[1] + normal[2] * viewPosition[2]) /
      Math.max(viewLength * normalLength, 0.000001);

    const w = Math.abs(clip[3]) < 0.000001 ? 0.000001 : clip[3];
    return {
      x: (clip[0] / w / 2 + 0.5) * canvas.clientWidth,
      y: (0.5 - clip[1] / w / 2) * canvas.clientHeight,
      facing,
    };
  }

  // True while the camera is moving by itself, i.e. frames need to keep being drawn.
  public isMoving(): boolean {
    return (
      this.animations.length > 0 ||
      this.zoomAnimations.length > 0 ||
      this.velocity.latitude !== 0 ||
      this.velocity.longitude !== 0 ||
      (this.idleSpinSpeed !== 0 && !this.dragging) ||
      Math.abs(this.zoom - this.targetZoom) > 0.0001
    );
  }

  // Render the map for the time `now`.
  public draw(now: number) {
    // Time since the last frame. Capped, so a pause in drawing doesn't cause a jump.
    const dt =
      this.lastDrawTime === undefined ? 0 : Math.min(Math.max(now - this.lastDrawTime, 0), 0.1);
    this.lastDrawTime = now;

    this.clearCanvas();
    this.updatePosition(now);
    this.updateMotion(dt);
    this.updateZoom(now, dt);

    this.projectionMatrix = getProjectionMatrix(this.gl, this.zoom);
    this.viewMatrix = this.computeViewMatrix();
    this.globe.draw(this.projectionMatrix, this.viewMatrix, this.colors);

    // Size the marker so it keeps the same size on screen at every zoom level.
    const markerSize = locationMarkerSizePx * this.worldUnitsPerPixel();

    // Draw the appropriate location marker depending on our connection state.
    switch (this.connectionState) {
      case ConnectionState.disconnected:
        this.locationMarkerUnsecure.draw(
          this.projectionMatrix,
          this.viewMatrix,
          this.targetCoordinate,
          markerSize,
        );
        break;
      case ConnectionState.connected:
        this.locationMarkerSecure.draw(
          this.projectionMatrix,
          this.viewMatrix,
          this.targetCoordinate,
          markerSize,
        );
        break;
    }

    this.cityDots.draw(this.projectionMatrix, this.viewMatrix, this.pixelRatio());

    if (!this.isMoving()) {
      // Nothing moves by itself: the next frame is drawn when something changes.
      this.lastDrawTime = undefined;
      this.animationEndListener?.();
    }
  }

  private computeViewMatrix(): mat4 {
    const viewMatrix = mat4.create();

    // Move the camera back `this.zoom` away from the center of the globe.
    mat4.translate(viewMatrix, viewMatrix, [0.0, 0.0, -this.zoom]);

    // Rotate the globe so the camera ends up looking down on `this.coordinate`.
    const [theta, phi] = coordinates2thetaphi(this.coordinate);
    mat4.rotateX(viewMatrix, viewMatrix, phi);
    mat4.rotateY(viewMatrix, viewMatrix, -theta);

    return viewMatrix;
  }

  private pixelRatio(): number {
    const canvas = this.gl.canvas as HTMLCanvasElement;
    return this.gl.drawingBufferWidth / Math.max(canvas.clientWidth, 1);
  }

  private clampZoom(zoom: number): number {
    return Math.min(Math.max(zoom, minZoom), this.overviewZoom() * maxZoomOverOverview);
  }

  // Applies inertia and the idle spin.
  private updateMotion(dt: number) {
    if (this.dragging || this.animations.length > 0 || dt === 0) {
      return;
    }

    const decay = Math.exp(-inertiaDamping * dt);
    this.velocity = {
      latitude: this.velocity.latitude * decay,
      longitude: this.velocity.longitude * decay,
    };
    if (Math.hypot(this.velocity.latitude, this.velocity.longitude) < minInertiaSpeed) {
      this.velocity = { latitude: 0, longitude: 0 };
    }

    this.coordinate = clampCameraCoordinate({
      latitude: this.coordinate.latitude + this.velocity.latitude * dt,
      longitude: this.coordinate.longitude + (this.velocity.longitude - this.idleSpinSpeed) * dt,
    });
  }

  private clearCanvas() {
    this.gl.clearColor(...this.colors.space); // Set the clear color to space color
    this.gl.clearDepth(1.0);
    this.gl.enable(this.gl.DEPTH_TEST); // Enable depth testing
    this.gl.depthFunc(this.gl.LEQUAL); // Near things obscure far things

    // Clear the canvas before we start drawing on it.
    this.gl.clear(this.gl.COLOR_BUFFER_BIT | this.gl.DEPTH_BUFFER_BIT);
  }

  // Private function that just updates internal animation state to match with time `now`.
  private updatePosition(now: number) {
    if (this.animations.length === 0) {
      return;
    }

    // Compute lerp position and ratio of the newest animation
    const lastAnimation = this.animations[this.animations.length - 1];
    let [coordinate, ratio] = lastAnimation.compute(now);
    if (ratio >= 1.0) {
      // Animation is done. We can empty the animations array
      this.animations = [];
    }

    // Loop through all previous animations (that are still in progress) backwards and
    // lerp between them to compute our actual location.
    for (let i = this.animations.length - 2; i >= 0; i--) {
      const [previousPoint, animationRatio] = this.animations[i].compute(now);
      coordinate = lerpVector(previousPoint, coordinate, ratio);
      // If this animation is finished, none of the animations [0, i) will have any effect,
      // so they can be pruned
      if (animationRatio >= 1.0 && i > 0) {
        this.animations = this.animations.slice(i, this.animations.length);

        break;
      }
      ratio = animationRatio;
    }

    // Set our coordinate and zoom to the values interpolated from all ongoing animations.
    this.coordinate = coordinate.toCoordinate();
  }

  // Private function that updates the current zoom level according to ongoing animations, or
  // smoothly moves it towards `targetZoom` when there are none.
  private updateZoom(now: number, dt: number) {
    if (this.zoomAnimations.length === 0) {
      const difference = this.targetZoom - this.zoom;
      if (Math.abs(difference) <= 0.0001) {
        this.zoom = this.targetZoom;
      } else if (dt > 0) {
        this.zoom += difference * (1 - Math.exp(-zoomSmoothing * dt));
      }
      return;
    }

    const lastZoomAnimation = this.zoomAnimations[this.zoomAnimations.length - 1];
    let [zoom, ratio] = lastZoomAnimation.compute(now);

    if (ratio >= 1.0) {
      // Animation is done. We can empty the animations array
      this.zoomAnimations = [];
    }

    // Loop through all previous animations (that are still in progress) backwards and
    // lerp between them to compute our actual location.
    for (let i = this.zoomAnimations.length - 2; i >= 0; i--) {
      const [previousZoom, animationRatio] = this.zoomAnimations[i].compute(now);
      zoom = lerp(previousZoom, zoom, ratio);
      // If this animation is finished, none of the animations [0, i) will have any effect,
      // so they can be pruned
      if (animationRatio >= 1.0 && i > 0) {
        this.zoomAnimations = this.zoomAnimations.slice(i, this.zoomAnimations.length);
        break;
      }
      ratio = animationRatio;
    }

    // Set our coordinate and zoom to the values interpolated from all ongoing animations.
    this.zoom = zoom;
    if (this.zoomAnimations.length === 0) {
      this.targetZoom = this.zoom;
    }
  }
}

// The point on the unit sphere for a coordinate, in the globe's own (model) space. Matches how the
// location marker is placed: rotateY(longitude), then rotateX(-latitude), then out along z.
export function coordinateToPoint(coordinate: Coordinate): [number, number, number] {
  const [theta, phi] = coordinates2thetaphi(coordinate);
  return [Math.cos(phi) * Math.sin(theta), Math.sin(phi), Math.cos(phi) * Math.cos(theta)];
}

// Keeps the camera away from the poles and the longitude within -180 to 180 degrees.
function clampCameraCoordinate(coordinate: Coordinate): Coordinate {
  const latitude = Math.min(Math.max(coordinate.latitude, -maxCameraLatitude), maxCameraLatitude);
  let longitude = ((((coordinate.longitude + 180) % 360) + 360) % 360) - 180;
  if (!Number.isFinite(longitude)) {
    longitude = 0;
  }
  return { latitude: Number.isFinite(latitude) ? latitude : 0, longitude };
}

function initGlOptions(gl: WebGL2RenderingContext) {
  // Hide triangles not facing the camera
  gl.enable(gl.CULL_FACE);
  gl.cullFace(gl.BACK);

  // Enable transparency (alpha < 1.0)
  gl.enable(gl.BLEND);
  gl.blendFunc(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA);
}

function getProjectionMatrix(gl: WebGL2RenderingContext, zoom: number): mat4 {
  // Enables using gl.UNSIGNED_INT for indexes. Allows 32 bit integer
  // indexes. Needed to have more than 2^16 vertices in one buffer.
  // Not needed on WebGL2 canvases where it's enabled by default
  // const ext = gl.getExtension('OES_element_index_uint');

  // Create a perspective matrix, a special matrix that is
  // used to simulate the distortion of perspective in a camera.
  const fieldOfView = (angleOfView / 180) * Math.PI; // in radians
  const canvas = gl.canvas as HTMLCanvasElement;
  const aspect = canvas.clientWidth / Math.max(canvas.clientHeight, 1);
  // The near and far planes follow the zoom: the near plane must stay in front of the globe's
  // surface when zoomed in close (or the surface gets cut away), while keeping the planes far apart
  // relative to the distance loses depth precision (the land and its borders start to flicker).
  const zNear = Math.min(Math.max((zoom - 1) * 0.5, 0.002), 1);
  const zFar = zoom + 2;
  const projectionMatrix = mat4.create();
  mat4.perspective(projectionMatrix, fieldOfView, aspect, zNear, zFar);

  return projectionMatrix;
}

// Draws primitives of type `mode` (TRIANGLES, LINES etc) using vertex positions from
// `positionBuffer` at indices in `indices` with the color `color` and using the shaders in
// `programInfo`.
function drawBufferElements(
  gl: WebGL2RenderingContext,
  programInfo: ProgramInfo,
  projectionMatrix: mat4,
  modelViewMatrix: mat4,
  positionBuffer: WebGLBuffer,
  indices: IndexBuffer,
  color: ColorRgba,
  mode: GLenum,
) {
  {
    gl.bindBuffer(gl.ARRAY_BUFFER, positionBuffer);
    gl.vertexAttribPointer(
      programInfo.attribLocations.vertexPosition,
      3, // num components
      gl.FLOAT, // type
      false, // normalize
      0, // stride
      0, // offset
    );
    gl.enableVertexAttribArray(programInfo.attribLocations.vertexPosition);
  }

  // Tell WebGL which indices to use to index the vertices
  gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, indices.indexBuffer);

  // Set the shader uniforms
  gl.uniform4fv(programInfo.uniformLocations.color!, color);
  gl.uniformMatrix4fv(programInfo.uniformLocations.projectionMatrix, false, projectionMatrix);
  gl.uniformMatrix4fv(programInfo.uniformLocations.modelViewMatrix, false, modelViewMatrix);

  gl.drawElements(mode, indices.length, gl.UNSIGNED_INT, 0);
}

// Allocates and returns an ELEMENT_ARRAY_BUFFER filled with the Uint32 indices in `indices`.
// On a WebGL1 canvas the `OES_element_index_uint` extension must be loaded.
function initIndexBuffer(gl: WebGL2RenderingContext, indices: ArrayBuffer): IndexBuffer {
  const indexBuffer = gl.createBuffer()!;
  gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, indexBuffer);
  gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, indices, gl.STATIC_DRAW);
  return {
    indexBuffer: indexBuffer,
    // Values are 32 bit, i.e. 4 bytes per value
    length: indices.byteLength / 4,
  };
}

// Allocates and returns an ARRAY_BUFFER filled with the Float32 data in `data`.
// This type of buffer is used for vertex coordinate data and color values.
function initArrayBuffer(gl: WebGL2RenderingContext, data: ArrayBuffer) {
  const arrayBuffer = gl.createBuffer()!;
  gl.bindBuffer(gl.ARRAY_BUFFER, arrayBuffer);
  gl.bufferData(gl.ARRAY_BUFFER, data, gl.STATIC_DRAW);
  return arrayBuffer;
}

// Initialize a shader program, so WebGL knows how to draw our data
function initShaderProgram(gl: WebGL2RenderingContext, vsSource: string, fsSource: string) {
  const vertexShader = loadShader(gl, gl.VERTEX_SHADER, vsSource)!;
  const fragmentShader = loadShader(gl, gl.FRAGMENT_SHADER, fsSource)!;

  const shaderProgram = gl.createProgram()!;
  gl.attachShader(shaderProgram, vertexShader);
  gl.attachShader(shaderProgram, fragmentShader);
  gl.linkProgram(shaderProgram);

  // See if creating the shader program was successful
  if (!gl.getProgramParameter(shaderProgram, gl.LINK_STATUS)) {
    throw new Error('Failed to create shader program');
  }

  return shaderProgram;
}

// creates a shader of the given type, uploads the source and compiles it.
function loadShader(gl: WebGL2RenderingContext, type: GLenum, source: string) {
  const shader = gl.createShader(type)!;
  gl.shaderSource(shader, source);
  gl.compileShader(shader);

  // See if the shader compiled successfully
  if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) {
    log.error('An error occurred compiling the shaders: ' + gl.getShaderInfoLog(shader));
    gl.deleteShader(shader);
    return null;
  }

  return shader;
}

// Takes coordinates in degrees and outputs [theta, phi]
function coordinates2thetaphi(coordinate: Coordinate) {
  const phi = coordinate.latitude * (Math.PI / 180);
  const theta = coordinate.longitude * (Math.PI / 180);
  return [theta, phi];
}

// Returns a `Vector` between c1 and c2.
// ratio=0.0 returns c1. ratio=1.0 returns c2.
function lerpVector(c1: Vector, c2: Vector, ratio: number) {
  const x = lerp(c1.x, c2.x, ratio);
  const y = lerp(c1.y, c2.y, ratio);
  return new Vector(x, y);
}

// Performs linear interpolation between two floats, `x` and `y`.
function lerp(x: number, y: number, ratio: number) {
  return x + (y - x) * ratio;
}

// The shortest coordinate change from c1 to c2.
// Returns a vector representing the movement needed to go from c1 to c2 (as a `Vector`)
// The input vectors are expected to be lat/long coordinates *in degrees*
function shortestPath(c1: Vector, c2: Vector) {
  let longDiff = c2.y - c1.y;
  if (longDiff > 180) {
    longDiff -= 360;
  } else if (longDiff < -180) {
    longDiff += 360;
  }
  return new Vector(c2.x - c1.x, longDiff);
}

// smooths out a linear 0-1 transition into an accelerating and decelerating transition
function smoothTransition(x: number) {
  return 0.5 - 0.5 * Math.cos(x * Math.PI);
}

// Returns vertex positions and color values for a circle.
// `offset` is a vector of x, y and z values determining how much to offset the circle
// position from origo
function circleFanVertices(
  numEdges: number,
  radius: number,
  offset: [number, number, number],
  centerColor: ColorRgba,
  ringColor: ColorRgba,
) {
  const positions = [...offset];
  const colors = [...centerColor];
  for (let i = 0; i <= numEdges; i++) {
    const angle = (i / numEdges) * 2 * Math.PI;
    const x = offset[0] + radius * Math.cos(angle);
    const y = offset[1] + radius * Math.sin(angle);
    const z = offset[2];
    positions.push(x, y, z);
    colors.push(...ringColor);
  }
  return { positions: positions, colors: colors };
}

// Good resources:
// https://www.youtube.com/watch?v=aVwxzDHniEw - The Beauty of Bézier Curves
// https://splines.readthedocs.io/en/latest/rotation/slerp.html - slerp - spherical lerp
